# Änderungsverlauf

Was sich in JustDNS getan hat, in einfacher Sprache. Eine englische Fassung
dieser Datei liegt daneben: [CHANGELOG.md](CHANGELOG.md). Datumsangaben im
Format Jahr-Monat-Tag.

## [1.4.0-rc2] - 2027-01-02 (Beta)

### Fehlerbehebung
- Cluster-VIP: fehlende libc-Abhaengigkeit fuer arm64-Build ergaenzt

## [1.4.0-rc1] - 2027-01-02 (Beta)

### Cluster
- Virtuelle Cluster-DNS-Adresse (VIP): Nodes waehlen automatisch einen VIP-Halter per Election, Clients koennen eine einzelne DNS-Adresse fuer den gesamten Cluster nutzen. Separat aktivierbar, Mesh bleibt unberuehrt
- VIP-Failover bei Ausfall des aktiven Nodes, Quorum ab 3 Nodes, Priority je Node konfigurierbar

### Web
- HTTP/3 (QUIC): Dashboard wird automatisch per HTTP/3 ausgeliefert wenn HTTPS aktiv ist. Browser upgraden per Alt-Svc-Header, selber Port (UDP neben TCP). Deaktivierbar per JUSTDNS_DISABLE_H3=1

### Sicherheit
- Abhaengigkeiten aktualisiert: idna, glob, minimatch (5 Dependabot-Alerts behoben)

### Listen
- Testlauf wartet nicht mehr auf eine laufende Aktualisierung

## [1.3.4] - 2027-01-01

### Sicherheit
- Listen-Abos: oeffentliche Feed-URLs, die per Redirect oder DNS-Rebinding auf lokale/private Adressen umleiten, werden jetzt auf jedem Hop blockiert. Admin-LAN-Mirrors (direkt eingetragene private URLs) sind nicht betroffen. Gemeldet von Ugur Celik (ucsurf), GitHub @ucsurf

## [1.3.3] - 2026-12-31

### Allgemein
- Kleine Neujahrs-Ueberraschung beim ersten Anmelden im neuen Jahr

### Listen
- Hagezi-Blocklisten laden bei Ausfall des Haupt-Mirrors automatisch vom naechsten: dnsbunker und GitHub stehen als Fallback bereit
- Abos im AdGuard-Format werden nicht mehr als leer abgelehnt: Zeilen mit Optionen zaehlten bisher nicht als Regeln, deshalb verwarf die Pruefung solche Listen mit "keine Regeln erkannt"
- Regeln mit Optionen aus Abos wirken jetzt beim Filtern. $important, $dnstype und @@-Ausnahmen wurden bisher gelesen und angezeigt, beim Aufloesen aber nicht beruecksichtigt
- Regeln, die JustDNS nicht vollstaendig umsetzen kann, werden ganz uebersprungen statt teilweise angewendet: ein unbekannter Record-Typ, eine gemischte Schreibweise wie $dnstype=A|~AAAA und ein ungueltiger $denyallow-Wert wirkten bisher weiter als in der Regel steht
- Grosse Abos brauchen beim Einlesen weniger Arbeitsspeicher und werden je Aktualisierung nur noch einmal gelesen

### JustHome
- Portale koennen jetzt unter einer eigenen Domain mit oeffentlichem Zertifikat (JustACME) erreichbar sein, nicht nur unter .justdns mit lokaler CA
- Domain-Eingabe und Zertifikats-Auswahl im Portal-Konfigurator
- Eigene Domain und lokales Zertifikat schliessen sich gegenseitig aus
- Kollisionspruefung gegen andere Portale, JustPort-Eintraege und manuelle Rewrites

## [1.3.2] - 2026-12-31

### Allgemein
- Fertige Listen aktualisieren wieder: bestehende Abos behielten nach dem Umzug auf den GitLab-Mirror ihre alte GitHub-Adresse und meldeten "HTTP 404"
- Adresse eines fertigen Abos folgt ab jetzt immer dem Katalog, auch bei kuenftigen Umzuegen der Quelle

## [1.3.1] - 2026-12-31

### Allgemein
- Hagezi-Listen auf GitLab-Mirror umgestellt (GitHub-Account gesperrt, alle URLs 404)
- 20 Abhaengigkeiten auf aktuelle Versionen aktualisiert (u.a. tokio, axum, hyper, rustls, serde, chrono, ring)

### JustConnect
- Terminal-Farbschema passt sich an alle 4 Welten (Horizont/Nacht/Bernstein/Kontrast) + Hell/Dunkel an
- Script-Editor mit Syntax-Highlighting (CodeMirror, Shell/Bash)
- Host duplizieren, Favoriten/Pinning, Host-Tags, Drag-and-Drop, Bulk-Aktionen
- Tastatur-Shortcut Ctrl+N fuer neue Verbindung
- Script loeschen mit Bestaetigungsdialog, Scrollback 10 000 Zeilen
- Kontextmenue per Tastatur (Shift+F10), Screenreader-Zugang
- Alle ConnectScripts-Texte uebersetzt (DE+EN, 54 Keys)
- Script-Runner aufgeraeumt (Duplikation entfernt), Host-Key TOFU, Cron-Validierung, WS-Limit
- Cron-Scheduler: Scripts laufen automatisch nach Zeitplan
- Script-Verlauf: letzte 25 Laeufe je Script persistent
- SSH-Agent-Forwarding: Toggle pro Host
- Keyboard-Interactive-Auth: 2FA-Challenges im Terminal-Dialog
- Sitzungsaufzeichnung: optionales Recording pro Host (asciicast v2), Wiedergabe/Download
- SFTP-Dateimanager: Verzeichnisse durchsuchen, hoch-/runterladen, Umbenennen, Loeschen
- RDP-Session Backend: ironrdp-Integration, TLS/NLA, Frame-Decode, FastPath-Input (UI folgt)

### JustDHCP
- Deaktivieren ueber Module-Seite stoppt den DHCP-Server jetzt korrekt
- Statische Leases manuell anlegen, bearbeiten, loeschen
- Lease-Tabelle sortierbar (IP, MAC, Hostname, Pool, Vergeben, Ablauf)
- Event-Log Zeitfilter (Von/Bis), MAC-Vendor-Erkennung (250+ Hersteller)
- Auto-Refresh / Live-Toggle (5s), Benachrichtigungen (Pool >90%, IP-Konflikt, neues Geraet)
- Lease-Export als CSV

### JustPort (Reverse-Proxy)
- HTTP/2 zum Target: Auto-Negotiation per ALPN, Fallback auf HTTP/1.1
- Load Balancing: Round-Robin, Weighted, Least-Connections, IP-Hash
- Pfad-basiertes Routing: Prefix- und Exakt-Match
- Rate Limiting: pro IP und optional global je Eintrag
- Redirects: HTTP auf HTTPS, Domain-Redirects
- Response-Cache: respektiert Cache-Control, manuelles Override je Eintrag
- Access-Log: eigene Ansicht unter /justport/log

### JustZone
- Neue Spalte "Zuletzt verwendet": zeigt pro Eintrag, wann eine DNS-Anfrage ihn zuletzt getroffen hat
- Zeitstempel ueberlebt Neustarts (Flush alle 5 Minuten und beim Herunterfahren)

### Statistik
- Erlaubt-Aufschluesselung zeigt Cache- und lokale Treffer getrennt

### Reverse-Proxy
- Warnung "Ziel ist eine interne Adresse" nur noch einmal beim Laden statt bei jedem Request

## [1.3.1-rc6] - 2026-12-30 (Beta)

### JustDHCP
- Deaktivieren ueber Module-Seite stoppt den DHCP-Server jetzt korrekt
- Statische Leases manuell anlegen, bearbeiten, loeschen
- Lease-Tabelle sortierbar (IP, MAC, Hostname, Pool, Vergeben, Ablauf)
- Event-Log Zeitfilter (Von/Bis)
- MAC-Vendor-Erkennung (250+ Hersteller)
- Auto-Refresh / Live-Toggle (5s Intervall)
- Benachrichtigungen: Pool >90%, IP-Konflikt, neues Geraet
- Lease-Export als CSV

### JustConnect
- Terminal-Farbschema passt sich an alle 4 Welten (Horizont/Nacht/Bernstein/Kontrast) + Hell/Dunkel an
- Script-Editor mit Syntax-Highlighting (CodeMirror, Shell/Bash)
- Host duplizieren: Kontextmenue-Eintrag zum Kopieren eines Hosts
- Favoriten/Pinning: Stern am Host, Favoriten im Baum oben sortiert
- Host-Tags: Filterung im Baum nach frei vergebenen Labels
- Drag-and-Drop: Hosts zwischen Ordnern verschieben, Terminal-Tabs umsortieren
- Bulk-Aktionen: mehrere Hosts gleichzeitig loeschen oder verschieben
- Tastatur-Shortcut Ctrl+N fuer neue Verbindung
- Script loeschen mit Bestaetigungsdialog
- Scrollback auf 10 000 Zeilen erhoeht
- Kontextmenue per Tastatur erreichbar (Shift+F10)
- Script-Liste fuer Screenreader zugaenglich (role="button")
- Alle ConnectScripts-Texte uebersetzt (DE+EN, 54 Keys)
- Script-Runner: Code-Duplikation aufgeloest (3 Funktionspaare zusammengefuehrt)
- Host-Key TOFU fuer Script-Laeufe (kein blinder Accept mehr bei Erstkontakt)
- Cron-Ausdruck wird beim Speichern validiert
- WebSocket-Output-Limit 10 MB pro interaktiver Session
- Cron-Scheduler: Scripts laufen automatisch nach Zeitplan (neuer Hintergrund-Task)
- Script-Verlauf: letzte 25 Laeufe je Script persistent, Uhr-Button im UI
- SSH-Agent-Forwarding: Toggle pro Host, leitet SSH-Agent durch
- Keyboard-Interactive-Auth: 2FA-Challenges im Terminal-Dialog
- Sitzungsaufzeichnung: optionales Recording pro Host (asciicast v2), Wiedergabe/Download im UI
- SFTP-Dateimanager: Verzeichnisse durchsuchen, Dateien hoch-/runterladen, Umbenennen, Loeschen (neuer Tab neben Terminal)
- RDP-Session Backend: ironrdp-Integration, TLS/NLA, Frame-Decode, FastPath-Input (UI-Anbindung folgt)
- Objekt-Limits in der Doku ergaenzt (Ordner 100, Hosts 1000, Credentials 500 usw.)
- Script-Parameter-Details dokumentiert (Standardwert, Pflichtfeld)

## [1.3.1-rc4] - 2026-12-30 (Beta)

### JustPort (Reverse-Proxy)
- HTTP/2 zum Target: Auto-Negotiation per ALPN, Fallback auf HTTP/1.1
- Load Balancing: Round-Robin, Weighted, Least-Connections, IP-Hash
- Pfad-basiertes Routing: Prefix- und Exakt-Match, laengster Prefix gewinnt
- Rate Limiting: pro IP und optional global je Eintrag, Limits frei einstellbar
- Redirects: automatisch HTTP auf HTTPS, Domain-Redirects (alte Domain auf neue)
- Response-Cache: respektiert Cache-Control, manuelles Override je Eintrag (TTL, Max-Body)
- Access-Log: eigene Protokollansicht unter /justport/log (Host-Filter, Status-Farben, Latenz)

## [1.3.1-rc3] - 2026-12-29 (Beta)

### JustZone
- Neue Spalte "Zuletzt verwendet": zeigt pro Eintrag, wann eine DNS-Anfrage ihn zuletzt getroffen hat
- Zeitstempel ueberlebt Neustarts (Flush alle 5 Minuten und beim Herunterfahren)

### Statistik
- Erlaubt-Aufschluesselung zeigt Cache- und lokale Treffer getrennt

## [1.3.1-rc2] - 2026-12-28 (Beta)

### Reverse-Proxy
- Warnung "Ziel ist eine interne Adresse" erscheint nur noch einmal beim Laden der Konfiguration statt bei jedem HTTP-Request

## [1.3.1-rc1] - 2026-12-28 (Beta)

### Allgemein
- 20 Abhaengigkeiten auf aktuelle Versionen aktualisiert (u.a. tokio, axum, hyper, rustls, serde, chrono, ring, maxminddb, rust-embed, zip)

## [1.3.0] - 2026-12-27

### Eigene Listen (neu)
- Eigene benannte Freigabe- und Sperrlisten anlegen, mit Farbe und Emoji
- Eintrags-Editor: Domains direkt in der Liste hinzufuegen, entfernen, ein- und ausschalten und mit Notiz versehen
- Suchfeld im Eintraege-Modal, filtert live nach Domain und Notiz
- Listen als .justlist-Datei exportieren und importieren
- Listen per URL abonnieren, Auto-Update alle 6 Stunden, lokale Aenderungen bleiben erhalten
- Listen per Client oder Gruppe zuweisbar
- Protokoll: Domain direkt in eine Liste aufnehmen
- Eigene Freigaben gelten auch gegen Phishing, NRD, CNAME-Uncloaking und Threat-IPs
- Die alte Eigene-Regeln-Sektion ist abgeloest

### Anmeldung mit OIDC (neu)
- Externe Identitaetsprovider (Keycloak, Authentik, Authelia und andere) fuer die Anmeldung per OpenID Connect
- Provider werden unter Benutzer eingerichtet, die Anmeldeseite zeigt die Schaltflaechen von selbst
- Lokaler Admin bleibt Pflicht und immer erreichbar
- Rollen-Mapping: OIDC-Gruppen koennen automatisch auf Admin, Editor oder Viewer gemappt werden
- Provider werden im Verbund automatisch auf alle Nodes verteilt
- Ein nicht erreichbarer Provider bremst die lokale Anmeldung nicht

### Verwaltungsprotokoll
- IP-Adresse und Browserkennung bei Anmeldungen aufgezeichnet
- Node-ID bei jedem Eintrag, im Verbund wandern Eintraege der Follower zum Hauptnode
- Filter nach Benutzer, Aktion und Ergebnis, 50 Eintraege je Seite
- Detail-Aufklapper mit IP, Browserkennung und Node, dazu CSV-Export
- Neue Aktionen: DNS-Cache leeren, GeoIP-Datenbank laden, Schutz-Pause mit Dauer

### Design
- Vier Farbwelten: Horizont, Nacht, Bernstein und Kontrast, jede in hell und dunkel
- Umschalter mit Farbtupfern im Benutzermenue und im Tab Mehr, ein Klick wechselt sofort
- Kontrast-Welt ohne Glas und Schein, mit harten Linien und maximalem Textkontrast
- Hell und Dunkel bleiben davon getrennt einstellbar
- Die Wahl gilt je Browser und ist nicht Teil der Sicherung

### Statistik
- Vierte Donut-Karte Blockanteil: wie viel Prozent aller Anfragen im gewaehlten Zeitraum geblockt wurden
- Donut-Reihe bricht auf breiten Bildschirmen vierspaltig um, darunter zweispaltig
- Legende rutscht auf schmalen Karten unter den Ring, Namen sind wieder vollstaendig lesbar

### Konto und Einstellungen
- Benutzerliste zeigt die Herkunft eines Kontos (lokal oder OIDC)
- Lange Benutzernamen werden in der Liste nicht mehr abgeschnitten
- OIDC-Provider-Verwaltung mit zweispaltigem Formular, Provider-Symbol und Status

### JustSpeed
- Upload wurde deutlich zu hoch gemeldet, vor allem auf Anschluessen mit schwachem Upload
- Messung folgt jetzt der Methodik des RTR-Netztests: drei Verbindungen, 2 Sekunden Vortest, 7 Sekunden Messfenster
- Beim Upload zaehlen nur noch Daten, die der Gegenstelle bestaetigt wurden
- Ein Testlauf dauert dadurch rund 25 statt 30 Sekunden
- Hinweis: alte Eintraege im Verlauf stammen aus der frueheren Messung, neue Werte fallen niedriger aus

### Sicherheit
- Feed-Download begrenzt auf 256 MB gesamt und 1 MB pro Zeile
- DHCP: Zufalls-IDs per Betriebssystem-Zufallsgenerator statt Zeitstempel
- DHCP: Ratenlimit 10 Pakete/s pro MAC-Adresse, Tabelle auf 4096 begrenzt
- HA: Warnung im Log wenn ein Peer ohne TLS verbunden ist, Loopback und IPv6-mapped-IPv4 in Peer-URLs abgelehnt
- SSH: unbekannte Host-Keys werden mit Fingerprint protokolliert, stderr auf 512 KB begrenzt
- DNS TCP: uebergrosse Antworten (ueber 64 KB) werden sauber abgelehnt statt abgeschnitten
- DNS: IPv4-mapped-IPv6-Adressen werden von der Antwort-IP-Pruefung erfasst, Ratenlimit-Tabelle auf 16384 Eintraege begrenzt
- DNS Proxy: interne Zieladressen werden erkannt und gewarnt
- Zeitplaene: maximal 256 Eintraege
- Import: YAML-Tiefenpruefung zaehlt korrekt, SQLite-Import streamt Zeilen statt alles in den Speicher zu laden
- ACME: TXT-Records werden bei Cloudflare nicht mehr doppelt gequotet
- Fehlermeldungen bei Verbindungsproblemen zeigen keine internen Details mehr

### Verbessert
- DNS: Pipeline raeumt bei Absturz offene Anfragen zuverlaessig auf
- DNS: TLS-Zertifikatwechsel erfolgt atomar, kein kurzes Zeitfenster mehr
- DNS: DoH POST-Body wird ohne zusaetzliche Kopie verarbeitet, Fingerprint nutzt einen Buffer
- GeoIP: Multicast- und reservierte Adressen gelten nicht mehr als global
- Listen: Lock beim Zusammenfuehren wird frueher freigegeben
- DHCP: Konfiguration wird atomar geschrieben
- Konfiguration: Stundenangaben auf 0 bis 23, Cache-Groesse auf 8 bis 4096 MB begrenzt

### Anleitungen
- Neu: Schnellstart, DNS-Einrichtung, Glossar und FAQ, jeweils deutsch und englisch
- Neu: Anleitung zu den eigenen Listen und zur Darstellung
- Veraltete Versionsangaben, fehlende Abschnitte und Sprachfehler korrigiert

### Hinweise zum Update
- Bestehende Freigaben und Sperren wandern automatisch in die Listen Meine Freigaben und Meine Sperren, ein Hinweis-Banner erscheint beim ersten Oeffnen
- Eigene Listen gehen bei einem Rueckfall auf aeltere Versionen verloren
- JustDHCP und die Uebernahme aus Pi-hole und AdGuard bleiben weiterhin als Beta gekennzeichnet

## [1.2.0] - 2026-12-24

### JustGeo (neu)
- Neues Modul: DNS-Antworten nach Land blocken (Geo-Blocking auf Antwort-Ebene)
- Weltkarte mit Klick-to-Block, Laendersuche, Laender-Tags
- Drei Presets: Haeufige Threats, Eingeschraenkte Regionen, Nur DACH + EU
- CDN-Schutz: Cloudflare, Google, Akamai, CloudFront, Azure automatisch erlaubt
- GeoIP-Datenbank Live-Reload ohne Neustart, taeglicher Auto-Check, Status im UI
- Protokoll-Badge mit Laenderflagge und "JustGeo" als Quelle
- Aufklappbare Laenderliste mit Suche und Blocked/Allowed-Status
- Presets als Toggle (aktiv/aus, abwaehlbar) mit Beschreibung
- Private/Loopback-IPs werden nicht mehr gegen GeoIP geprueft
- JustGeo nur ueber Module erreichbar
- IPv4 und IPv6

### JustSpeed (neu)
- Neues Modul: periodische und manuelle Speedtests (Download, Upload, Latenz, Jitter, Paketverlust).
- Server-Auswahl automatisch per GeoIP und Latenz-Vortest ueber LibreSpeed-Server, eigener Server optional.
- Zeitplan: Wochentage und Uhrzeiten frei waehlbar, Tests laufen nur auf der Hauptnode.
- Erwartete Geschwindigkeit und Schwelle einstellbar, Benachrichtigung bei Unterschreitung.
- Live-Werte waehrend des Tests: Phase, Fortschrittsbalken und laufend aktualisierte Werte.
- Messung ueber 6 parallele Download- und 4 Upload-Verbindungen, Anlaufphase zaehlt nicht mit.
- Serverwahl prueft die Latenz aller Server der LibreSpeed-Liste parallel.
- Standortabfrage bei ip-api.com entfaellt, die oeffentliche IP geht nicht mehr an diesen Dienst.
- Zustimmungs-Dialog erklaert welche Daten an externe Dienste gehen.
- Ergebnisse 365 Tage gespeichert, im Cluster auf alle Nodes verteilt.

### JustDHCP (Beta-Modul)
- DNS-Registrierung: Bekommt ein Geraet eine Adresse, traegt JustDHCP es unter seinem Hostnamen in der Zone dhcp ein (z.B. laptop.dhcp). Eintrag faellt weg bei Release, Ablauf, Loeschung oder Hostname-Wechsel.
- Geraete koennen ihre Adresse verlaengern, Server traegt eigene Adresse in die Antwort ein.
- Eingestellte Netzwerkkarte wird benutzt, bei mehreren Netzen nur auf der gewaehlten Karte.
- Konflikt-Erkennung prueft Adressen wirklich. Belegte Adressen uebersprungen und eine Stunde gesperrt.
- Im Verbund vergibt nur noch der Hauptnode Adressen.
- Bridge-Netz: DHCP laesst sich nicht mehr einschalten, Grund auf der Seite und unter Zustand.
- Gateway nur noch wenn es ins Pool-Netz passt.
- Leases binnen Sekunden gesichert statt alle fuenf Minuten, stromausfall-sicher.
- Ereignisse auf Deutsch und Englisch, neuer Eintrag Konflikt.

### JustConnect
- Kopieren und Einfuegen im Terminal: Strg+Umschalt+C/V, auf dem Mac Cmd+C/V.
- Rechtsklick auf markierten Text kopiert ihn, Rechtsklick auf ein Wort markiert es.

### JustHome
- Portal-Designer: eigenes Bild als Kachel-Symbol hochladen, auch wenn schon ein Symbol gesetzt ist.
- Portal-Designer: Hintergrundfoto austauschen oder entfernen.

### Protokoll
- Detail-Panel einklappbar: Toggle-Button in der Toolbar, Tabelle nutzt dann die volle Breite.
- Panel oeffnet sich automatisch bei Klick auf eine Zeile.
- Domain-Spalte breiter, Domains werden seltener abgeschnitten.

### Verwaltung
- MFA-Reset per CLI: `justdns clear-mfa <user>` entfernt TOTP und Recovery-Codes ohne Passwort-Aenderung.
- `justdns reset-password --clear-mfa` setzt Passwort und MFA gleichzeitig zurueck.
- MFA-Reset per Umgebungsvariable: `JUSTDNS_CLEAR_MFA=user` entfernt MFA beim Containerstart (Docker).

### Installation (Beta)
- Keine Aenderungen, Hinweis bleibt bestehen.

### System
- Changelog auf der Update-Seite in der eingestellten UI-Sprache (DE oder EN).

## [1.1.0] - 2026-12-21

### JustDHCP (Beta-Modul)
- Mehrere DHCP-Pools mit eigenen Optionen (Subnet, Gateway, DNS, NTP, Domain, Lease-Dauer).
- Exclude-Ranges innerhalb eines Pools.
- Pool-Auswahl per giaddr (Relay/VLAN), Vendor Class, First-Free.
- PXE/TFTP-Boot (next-server, boot-filename) pro Pool.
- Vendor/Client Class Matching fuer geraetespezifische Zuweisung.
- Option 82 Relay Agent Info (DHCP-Relay-Support).
- Conflict Detection: ICMP-Ping vor Vergabe, Declined-IPs temporaer gesperrt.
- DNS-Integration: A-Records in Zone "dhcp" automatisch bei Lease-Vergabe/-Ablauf.
- Event-Log: Discover/Offer/Ack/Release/Decline/Expire/Conflict (Ring-Buffer 10k).
- HA-Failover: Leases zwischen Cluster-Nodes synchronisiert (Collection dhcpLease).
- Dynamische Leases in statische Zuweisung umwandeln.
- Abwaertskompatible Config-Migration (Single-Pool auf Multi-Pool).
- UI: Akkordeon-Pool-Karten mit Auslastungsbalken, Lease-Suche/Filter, farbkodiertes Event-Log.

### Installation (Beta)
- JustDNS laeuft im Debian-LXC jetzt auch ohne Docker, als systemd-Dienst. Anleitung: [LXC ohne Docker](docs/guides/lxc.de.md).
- Archiv je Architektur samt Pruefsummen an jedem Release.
- Ein-Klick-Update mit Ruecksprung auf die vorige Version falls der Dienst nicht hochkommt.
- Installer holt `smbclient` und `curl` nach; `JUSTDNS_SKIP_DEPS=yes` ueberspringt das.

### Filter und Listen
- Blockieren im Protokoll entfernt den Host von der Erlauben-Liste, Erlauben entfernt ihn von der Blockieren-Liste.
- Redirects bei URL-Abonnements behoben (bis 5 Hops, SSRF-Guard prueft jedes Ziel).
- User-Agent Header gesetzt (CDN-403 vermieden).
- Fehlergrund bei fehlgeschlagener Aktualisierung direkt sichtbar statt nur im Tooltip.
- Spezifische Fehlermeldungen: HTTP-Status + URL, DNS/TLS/Timeout klassifiziert, Zeilenanzahl bei 0 Regeln.
- Groessenlimit (64 MiB) fuer eigene Listen entfernt, beliebig grosse Listen werden unterstuetzt.

### Zertifikate
- HA-Sync ueberschreibt Standard-Zertifikat nicht mehr.
- SAN-Eintraege (IPs) im Standard-Cert korrekt.
- Standard-Cert bekommt lokale IP-Adressen als SAN bei CA-Neuausstellung; Dashboard per IP erreichbar (Safari-Fix).

### Anmeldung
- Logout loescht Session- und Remember-Cookie zuverlaessig, auch bei HTTP/HTTPS-Mix.
- Ungueltige Remember-Cookies werden beim naechsten Seitenaufruf automatisch entfernt.

### Verwaltung
- Passwort-Zuruecksetzung per CLI: `justdns reset-password <user>` setzt ein neues Passwort, `justdns list-users` zeigt alle Konten.
- Passwort-Zuruecksetzung per Umgebungsvariable: `JUSTDNS_RESET_PASSWORD=user:passwort` setzt das Passwort beim Containerstart (Docker).

### Einstellungen
- DNS-Cache-Groesse einstellbar (8 bis 1024 MB), Standard bleibt 64 MB.

### Updater
- Abgelehnter Port wird aus der Override-Datei entfernt, damit `docker compose up` nicht am selben Port scheitert.

### JustHome
- Eigenes Hintergrundfoto hochladen funktioniert wieder (CSP-Fix, auch Designer-Ansicht).

### Zustand
- LXC wird als Container erkannt. Arbeitsspeicher und Festplatte zeigen Container-Werte statt Host.
- Neustart-Hinweis nur wenn wirklich noetig.

### Sicherung
- NFS-Hinweis nennt nicht mehr faelschlich Raspberry Pi oder arm64 als Grund.

## [1.0.0] - 2026-12-17

Erstes Stable-Release. Fasst alle Betas seit v0.59.0 zusammen.

### JustDHCP (Beta-Modul)
- DHCPv4-Server als eigenstaendiges Modul aktivierbar.
- Adresspool, statische Zuweisungen, Lease-Tabelle.
- Interface-Erkennung automatisch, manuell ueberschreibbar.
- HA: Lease-Persistenz und Failover-Vorbereitung.
- UI nach Entwurf A: Statuskarten, Pool-Balken, eigenes Icon.

### Dienste sperren
- Katalog auf 176 Dienste in 17 Kategorien erweitert.
- Neue Kategorie KI-Dienste: ChatGPT, Claude, Google Gemini, Microsoft Copilot, Perplexity, Mistral, DeepSeek, Midjourney, Stability AI, Poe, Character.AI, ElevenLabs, Suno u.a.
- 112 Dienste-Icons aus simple-icons (vorher 16).

### Filterung
- Erweiterte Adblock-Syntax: `@@`-Ausnahmen, `$important`, `$dnstype`, `$denyallow`.
- Prioritaet: `$important`-Regeln gewinnen gegen Ausnahmen.
- Abo-Listen werden automatisch auf erweiterte Regeln geparst.

### Protokoll
- Domains ausblenden: mehrere Domains als Tags eingeben, Suffix-Treffer.
- Filter nach Blockliste (Dropdown, auch im Export).
- Transport je Anfrage sichtbar (DoT/DoH-Badge), filterbar.
- Clusterweit loeschen, Zeitraum waehlbar.

### Netzwerk + Docker
- `network_mode: host` als Standard, echte Client-IPs (IPv4+IPv6).
- Installations-Guide fuer Docker, Raspberry Pi, Unraid, Proxmox, NAS.

### Listen
- Export zeigt Listennamen statt interner ID.
- Treffer-Badge pro Liste als Link ins Protokoll.
- Top-Blocked-Eintraege verlinkt.

### Allgemein
- JustDHCP UI auf Dark-Theme-Tokens.
- Doku-Sync Action fuer docs/guides.

## [0.59.2-rc4] - 2026-12-17 (Beta)

### Filterung
- Erweiterte Adblock-Syntax: `@@`-Ausnahmen, `$important`, `$dnstype` (A, AAAA, MX etc.), `$denyallow` in Blocklisten.
- Prioritaet: `$important`-Regeln gewinnen gegen Ausnahmen.
- DNS-Abfragetyp wird aus der Query durchgereicht, `$dnstype`-Filter wirkt live.
- Abo-Listen werden automatisch auf erweiterte Regeln geparst.

## [0.59.2-rc3] - 2026-12-17 (Beta)

### Dienste sperren
- Katalog von 18 auf 159 Dienste erweitert, in 16 Kategorien (Social, Video, Messaging, Gaming, Musik, Streaming, Shopping, Nachrichten, Gluecksspiel, Dating, VPN, E-Mail, Produktivitaet, Bildung, Krypto, Erwachsene).

### Listen
- Treffer-Badge pro Liste ist jetzt ein klickbarer Link: oeffnet das Protokoll gefiltert auf diese Liste.

### Uebersicht + Statistik
- "Am haeufigsten geblockt"-Ueberschrift verlinkt ins Protokoll (gefiltert auf geblockte Anfragen).

## [0.59.2-rc2] - 2026-12-17 (Beta)

### JustDHCP
- Eigenes DHCP-Icon (Netzwerk-Radar) statt falschem JustConnect-Icon.
- Nav-Icon jetzt sichtbar.
- UI-Redesign: Statuskarten (Pool-Auslastung, aktive Leases, Server-Status), Card-Layout, Pool-Balken, Tags statisch/dynamisch, Speichern/Verwerfen.
- Netzwerk-Interface wird automatisch erkannt und vorausgefuellt.

## [0.59.2-rc1] - 2026-12-16 (Beta)

### JustDHCP (neues Modul)
- Eingebauter DHCPv4-Server: IPv4-Adressen, Gateway und DNS automatisch an Geraete im Netz vergeben.
- Adresspool (Start-/End-IP, Subnetz, Gateway, DNS, Domain, Lease-Dauer).
- Statische Zuweisungen (MAC zu fester IP).
- Lease-Tabelle im UI: MAC, IP, Hostname, Ablauf, statisch/dynamisch.
- Aktivierbar als Modul unter Einstellungen > Module.
- Auto-Start: Server startet automatisch wenn aktiviert, stoppt beim Deaktivieren.
- Lease-Persistenz: Leases alle 5 Minuten und beim Herunterfahren gespeichert, beim Start wiederhergestellt.
- HA-Vorbereitung: Lease-Sync-Schnittstelle fuer Cluster-Replikation, Failover-faehig.

## [0.59.1-rc2] - 2026-12-15 (Beta)

- Protokoll: Transport je Anfrage sichtbar (Tag DoT/DoH in der Zeile, Transport im Detail) und als Filter mit Mehrfachauswahl. Export und Download uebernehmen den Filter.
- Protokoll: Domains-ausblenden-Feld einzeilig statt mehrzeilig.
- Docker: network_mode host als Standard, echte Client-IPs (IPv4+IPv6) im Protokoll. Bridge-Modus weiterhin moeglich.

## [0.59.1-rc1] - 2026-12-15 (Beta)

- Protokoll: Domains ausblenden, Tag-Eingabe im Filter-Panel fuer mehrere Domains, Suffix-Treffer. Export uebernimmt den Filter.

## [0.59.0] - 2026-12-15

Alles aus den Betas 0.58.1-rc1 bis 0.58.2-rc2 in einer stabilen Version.

- Uebernahme: neues Modul, holt Sperren, Freigaben, Blocklisten-Abos und Geraete aus Pi-hole (v5 + v6) und AdGuard Home. Live ueber die API oder als Datei (Teleporter-Archiv, gravity.db, AdGuardHome.yaml). Erreichbar im Setup-Assistenten und als eigene Seite.
- Uebernahme: Vorschau mit Zahlen je Bereich vor dem Schreiben, Bereiche einzeln abwaehlbar. Es wird nur ergaenzt, Vorhandenes bleibt unberuehrt, Dubletten werden gezaehlt. Bericht nennt jeden nicht uebernommenen Eintrag mit Grund und laesst sich herunterladen.
- Uebernahme: keine Konten und keine Passwoerter werden uebernommen. Zugangsdaten der Quelle bleiben nur im Speicher und sind nach dem Lauf weg. Abgeschaltete Eintraege kommen abgeschaltet an, Wildcards werden zu Suffix-Regeln.
- Listen: Schalter je Eintrag, einzelne Sperren und Freigaben lassen sich abschalten ohne sie zu loeschen. Zahl neben der Liste zaehlt gespeicherte Eintraege, die wirksame Zahl steht darunter. Doppelte Namen werden zusammengelegt, Eintraege ohne Wirkung sind gekennzeichnet.
- Listen: Abonnierte Listen (Name, URL, Art) nachtraeglich bearbeiten, Namensfeld beim Abonnieren ist Pflicht. Upstream-Hostnamen werden automatisch freigestellt, Dry-Run zaehlt sie nicht als Treffer.
- Protokoll: Filter nach Blockliste, Dropdown zeigt Abos, Presets und eigene Blockliste. Export enthaelt den Listennamen statt der internen ID.
- Protokoll: Live auch mit gesetztem Filter. Neue Treffer erscheinen oben, aeltere Seiten bleiben stehen. Nur mit einem Bis-Zeitpunkt bleibt Live aus.
- Protokoll: clusterweit loeschen, Zeitraum waehlbar, alle Knoten bestaetigen die Bereinigung.
- Statistik: Zeitverlauf nutzt die volle Breite, zeigt Anfragen, Cache-Treffer und Geblockt zugleich. Jede Kennzahl hat ihren eigenen Sparkline. Neue Kennzahl Upstream-Anfragen. Vergleich zum Vorzeitraum bei den vier Hauptwerten. Aktive Geraete und Median-Latenz stimmen fuer alle Zeitraeume.
- Login: Checkbox "30 Tage angemeldet bleiben", signierter Remember-Token ueberlebt Neustarts. Nur ohne MFA, Passwort-Wechsel invalidiert. Abmelden beendet das Merken sofort.
- JustConnect: Custom Scripts fuer SSH-Verbindungen mit Live-Streaming (SSE), Rechtsklick-Menue, Script-Editor im Fullsize-Dialog.
- JustConnect: Sicherheitsmeldung in der SSH-Krypto-Bibliothek behoben (RUSTSEC-2026-0662).
- DNS: DDR-Erkennung (SVCB-Anfragen) konnte genutzt werden, um Filterlisten zu umgehen, behoben.
- Allgemein: Lange Dialoge auf Desktop scrollbar. Abhaengigkeiten und CI-Actions aktualisiert.

## [0.58.2-rc2] - 2026-12-14 (Beta)

- Protokoll: Filter nach Blockliste, Dropdown zeigt Abos, Presets und eigene Blockliste.
- Protokoll: Export enthaelt jetzt den Listennamen statt der internen ID.
- Protokoll: clusterweit loeschen, Zeitraum waehlbar, alle Knoten bestaetigen die Bereinigung.
- Uebernahme: oranger (Beta)-Hinweis am Import-Button im Setup-Assistenten.

## [0.58.2-rc1] - 2026-12-13 (Beta)

- Listen: Schalter je Eintrag, einzelne Sperren und Freigaben lassen sich abschalten ohne sie zu loeschen.
- Listen: Zahl neben der Liste zaehlt die gespeicherten Eintraege, die wirksame Zahl steht als eigener Satz darunter. Doppelte Namen werden beim Laden zu einer Zeile zusammengelegt, die angezeigte Zahl kann dadurch sinken, verloren geht nichts. Eintraege ohne Wirkung bleiben stehen und sind gekennzeichnet.
- Login: Abmelden beendet das 30-Tage-Merken jetzt wirklich. Bisher behielt der Browser den Merk-Cookie, ein abgemeldetes Geraet kam bis zu 30 Tage ohne Passwort herein.
- Uebernahme: neues Modul, holt Sperren, Freigaben, Blocklisten-Abos und Geraete aus Pi-hole und AdGuard Home. Live ueber die API von Pi-hole v6 und AdGuard oder als Datei, Teleporter-Archiv, gravity.db und AdGuardHome.yaml. Erreichbar im Setup-Assistenten und als eigene Seite.
- Uebernahme: Vorschau mit Zahlen je Bereich vor dem Schreiben, Bereiche einzeln abwaehlbar. Es wird nur ergaenzt, Vorhandenes bleibt unberuehrt, Dubletten werden gezaehlt. Bericht nennt jeden nicht uebernommenen Eintrag mit Grund und laesst sich herunterladen.
- Uebernahme: keine Konten und keine Passwoerter werden uebernommen. Zugangsdaten der Quelle bleiben nur im Speicher und sind nach dem Lauf weg.
- Uebernahme: abgeschaltete Eintraege der Quelle kommen abgeschaltet an, Wildcards werden zu Suffix-Regeln. Freigaben gelten in JustDNS auch fuer Unterdomains, der Assistent weist darauf hin.

## [0.58.1-rc12] - 2026-12-13 (Beta)

- Login: Checkbox "30 Tage angemeldet bleiben", signierter Remember-Token ueberlebt Neustarts. Nur ohne Zwei-Faktor-Anmeldung, Passwort-Wechsel invalidiert automatisch.

## [0.58.1-rc11] - 2026-12-13 (Beta)

- JustConnect: Script-Editor-Dialog war abgeschnitten, Inhalt fuellt jetzt den ganzen Dialog.

## [0.58.1-rc10] - 2026-12-13 (Beta)

- JustConnect: Script-Editor nutzt volle Dialogflaeche, Code-Bereich waechst mit.

## [0.58.1-rc9] - 2026-12-13 (Beta)

- JustConnect: Script-Editor-Dialog war abgeschnitten, Scroll fehlte, behoben.

## [0.58.1-rc8] - 2026-12-13 (Beta)

- DNS: DDR-Erkennung (SVCB-Anfragen) konnte genutzt werden, um Filterlisten zu umgehen, behoben.
- JustConnect: Scripts gaben immer Exit-Code null zurueck, behoben.
- JustConnect: Script-Ausfuehrung zeigt Output live Zeile fuer Zeile (SSE-Streaming).

## [0.58.1-rc7] - 2026-12-13 (Beta)

- JustConnect: Nach dem Anlegen eines Scripts brach die Seite ab, behoben.
- JustConnect: Der Script-Dialog nutzt jetzt die Displayflaeche, das Code-Feld waechst mit.
- JustConnect: Rechtsklick auf einen Server oeffnet ein Menue mit Verbinden, Bearbeiten und allen Scripts.

## [0.58.1-rc6] - 2026-12-13 (Beta)

- Listen: Beim Bearbeiten einer Liste bleibt das Namensfeld leer, wenn bisher nur die URL als Name gespeichert war.

## [0.58.1-rc5] - 2026-12-13 (Beta)

- Allgemein: Lange Dialoge (z.B. Script-Editor) wurden auf Desktop abgeschnitten, jetzt scrollbar.

## [0.58.1-rc4] - 2026-12-13 (Beta)

- Listen: Abonnierte Listen (Name, URL, Art) nachtraeglich bearbeiten, ohne loeschen und neu anlegen.
- Listen: Upstream-Hostnamen (DoT/DoH) werden automatisch freigestellt, damit Blocklisten nicht die eigenen Upstreams blockieren. Dry-Run zaehlt freigegebene Domains nicht mehr als Treffer.
- JustConnect: Custom Scripts fuer SSH-Verbindungen.

## [0.58.1-rc3] - 2026-12-13 (Beta)

- Listen: Beim Abonnieren einer eigenen Liste per URL muss jetzt ein Name vergeben werden. Bereits vorhandene Abonnements ohne Namen bleiben unverändert erhalten.
- Listen: Lange Namen und URLs sprengen die Zeile auf schmalen Geräten nicht mehr.
- Statistik: Der Zeitverlauf nutzt die volle Breite, zeigt Anfragen, Cache-Treffer und Geblockt zugleich und blendet beim Überfahren alle Werte zum jeweiligen Zeitpunkt ein. Bedienung auch per Pfeiltasten.
- Statistik: Jede Kennzahl oben hat ihren eigenen kleinen Verlauf. Aktive Geräte und Median-Latenz zeigten bisher den Verlauf der Anfragen.
- Statistik: Neue Kennzahl Upstream-Anfragen, also die Anfragen, die wirklich an einen Upstream gegangen sind.
- Statistik: Anfragen, Geblockt, Cache-Treffer und Upstream-Anfragen zeigen den Vergleich zum Vorzeitraum.
- Statistik: Aktive Geräte und Median-Latenz stimmen jetzt auch für Zeiträume über 24 Stunden. Die Werte sind dort Schätzwerte für den ganzen Zeitraum und als solche gekennzeichnet.
- Statistik: Antwortet die Node nicht, erscheint eine Fehlermeldung mit Schaltfläche zum erneuten Versuchen statt des Hinweises auf einen leeren Zeitraum.
- Statistik: Beim Wechsel des Zeitraums stehen keine veralteten Zahlen mehr unter der neuen Auswahl.
- Statistik: Blocklisten ohne Namen werden in der Auswertung gekürzt dargestellt, die Karte behält ihre Breite.

## [0.58.1-rc2] - 2026-12-12 (Beta)

- Protokoll: Live lässt sich jetzt auch mit gesetztem Filter einschalten. Neue Treffer erscheinen oben in der Liste, nachgeladene ältere Seiten bleiben stehen. Nur mit einem gesetzten Bis-Zeitpunkt bleibt Live aus, weil ein abgeschlossener Zeitraum nicht mehr wächst.

## [0.58.1-rc1] - 2026-12-12 (Beta)

- Abhängigkeiten: rustls, tokio, hyper, serde, chrono, DuckDB und die Build-Werkzeuge der Oberfläche auf aktuellen Stand gebracht. Am Verhalten ändert sich nichts.
- CI: Actions auf aktuelle Hauptversionen (checkout v7, setup-node v7, login-action v4).
- JustConnect: Sicherheitsmeldung in der Krypto-Bibliothek der SSH-Verbindungen behoben (RUSTSEC-2026-0662). In der alten Fassung konnten private Schlüssel über die Signatur-Schnittstelle preisgegeben werden.

## [0.58.0] - 2026-12-12

Alles aus den Betas 0.57.11-rc1 und 0.57.12-rc1 bis 0.57.12-rc24 in einer stabilen Version.

- **Security-Haertung**: 16 Findings aus Security-Audit behoben (4 High, 12 Medium).
- Auth: MFA-Neueinrichtung verlangt Passwort + TOTP + Session-Binding. MFA-Deaktivierung braucht TOTP-Code. API-Tokens erfassen letzten Verwendungszeitpunkt. Token-Widerruf loescht zugehoerige Sessions.
- DNS: SSRF-Schutz fuer Forwarding-Ziele. EDNS-Amplification begrenzt. Per-IP UDP-Buckets und TCP-Deadline gegen DNS-Flooding. Cache Byte-Budget und RRset-Cap.
- HA: Nur die Hauptnode darf Config-Push, Update und Drain ausloesen. Sync-Key braucht mindestens 32 Zeichen mit gemischten Zeichenklassen. Peer-Auth-Token enthaelt Methode und Pfad (Replay-Schutz). Roster-URLs gegen Metadata-/Link-Local-Adressen validiert.
- HA-Cluster: Limit von 4 auf 8 Nodes erhoeht. Auto-Eviction nach 7 Tagen ohne Sync. UI-Warnung ab Tag 3 offline.
- HA: NodeConfig Serde-Fehler beim Lesen entfernter Nodes behoben. IP-Felder im Cluster schreibgeschuetzt.
- HA: Cluster-Rejoin sauber moeglich (Grabstein-Vergleich, Handshake-Zeitstempel, Roster-Tombstone-Aufraeum).
- HA: Peer-Token-Bindung (401 bei Pfad mit Abfrageteil) behoben, betraf Cluster-Update und Live-Feed.
- Neustart aus der Oberflaeche: Zustand-Seite, Cluster-Neustart mehrerer Knoten, Suche (Strg+K) findet "Neustart".
- Netzwerk: neuer Schalter *IPv6 empfangen* unter Einstellungen > Netzwerk > Zugriff. Dual-Stack statt nur IPv4.
- IPv6-Dual-Stack: Container-Default auf `[::]:53` geaendert, UDP funktioniert mit `network_mode: host`.
- Updater: Grosse Versionsspruenge laufen in geprueften Stufen statt in einem Sprung.
- Updater: Volume `/keys` wird festgeschrieben, kein Schluesselverlust bei `docker compose down && up`.
- Updater: Fehlende Ports im Leerlauf nachziehen, auch ohne Versionssprung.
- Updater: Compose-Varianten (`compose.yaml`, `compose.yml`, `docker-compose.yaml`) werden gefunden.
- Updater: Registry-Host aus `JUSTDNS_UPDATE_IMAGE` ableiten statt hardcoded ghcr.io.
- Update-Pruefung: Docker-Registry als primaere Quelle statt GitHub-Tags-API.
- Benachrichtigungen: mehrere Methoden gleichzeitig (Webhook und E-Mail), einzeln ein-/ausschaltbar. SMTP mit STARTTLS/TLS, Testmail.
- Statistik-Seite: KPI-Karten mit Sparklines, Zeitfenster-Auswahl, Flaechendiagramm, Donut-Charts (Abfragetypen, Blockierungsgruende, Blocklisten, Cache-Ratio), Top-Listen.
- Prometheus: neue Counter `justdns_queries_by_type_total`, `justdns_blocked_by_reason_total`, `justdns_blocked_by_list_total`, `justdns_nrd_hits_total`.
- Zertifikate: JustDNS-CA einheitlich angezeigt, Fingerabdruck je Zertifikat, Download als `.crt` und `.pem` ueberall.
- Protokoll: Suche nach Geraetename funktioniert wieder. Lesefehler steht als Warnung im Journal.
- Session-Cookie: Secure-Flag bei Reverse-Proxy mit HTTPS (`X-Forwarded-Proto`).
- Listen: Subscription-URL-Pfade in Logs/API geschwaerzt.
- Uebersicht: *Aktivste Geraete* zeigt PTR-Namen aus Conditional Forwarding.
- Conditional Forwarding: Abzeichen *Namen* und Netz-Regel-Vorschlag.
- Einbahn-Grenze v0.48.1: ha.json ist ab v0.48.1 versiegelt, Warnung statt Fehler bei Rollback.
- Abhaengigkeit: serde_json 1.0.157 (RUSTSEC-2026-0650).
- CI: Cluster-Test entfernt (8 Clone-Tests decken den Update-Pfad ab).

## [0.57.12-rc24] - 2026-12-12 (Beta)

- HA: NodeConfig Serde-Fehler beim Lesen entfernter Nodes behoben (#276).
- HA: IP-Felder im Cluster schreibgeschuetzt, Aenderung nur nach Cluster-Aufloesung.
- HA: Doku fuer IP-Aenderung einzelner Nodes und im Cluster ergaenzt.

## [0.57.12-rc23] - 2026-12-12 (Beta)

- CI: Cluster-Test entfernt (8 Clone-Tests decken den Update-Pfad ab).

## [0.57.12-rc22] - 2026-12-12 (Beta)

- CI: Cluster-Test nicht mehr blockierend (Netzwerk-Isolation im CI-Runner).

## [0.57.12-rc21] - 2026-12-12 (Beta)

- Updater: Cluster-Test nutzt lokale Registry statt ghcr.io.

## [0.57.12-rc20] - 2026-12-11 (Beta)

- Updater: Cluster-Test Tag-Erkennung korrigiert.

## [0.57.12-rc19] - 2026-12-11 (Beta)

- Updater: Fehlrelease (Cluster-Test uebersprungen).

## [0.57.12-rc18] - 2026-12-11 (Beta)

- Updater: Fehlrelease (Changelog fehlte).

## [0.57.12-rc17] - 2026-12-11 (Beta)

- Updater: Registry-Host aus JUSTDNS_UPDATE_IMAGE ableiten statt hardcoded ghcr.io.

## [0.57.12-rc16] - 2026-12-11 (Beta)

- Statistik: Sparklines in allen KPI-Karten mit Gradient und Endpunkt.
- Statistik: Donut-Charts neu gezeichnet, Legende seitlich mit Prozentzahl.
- Statistik: Median zeigt "< 1 ms" statt "0.000 ms" bei Cache-Antworten.
- Statistik: Donuts in 3er-Reihe, Listen in 2er-Reihe, responsive Umbrueche.

## [0.57.12-rc14/rc15] - 2026-12-11 (Beta)

- Fehlrelease: rc14 fehlten die Statistik-Aenderungen, rc15 fehlten Docs/Screenshots. Beide durch rc16 ersetzt.

## [0.57.12-rc13] - 2026-12-11 (Beta)

- Statistik: KPI-Karten einheitlich gestaltet, Cache-Treffer passt jetzt ins Gesamtbild.
- Statistik: Median-Latenz zeigt passende Nachkommastellen je nach Wert.
- Statistik: Donut-Legende zeigt Prozentzahlen, lange Namen werden sauber abgeschnitten.
- Statistik: Gewaehlter Zeitraum gilt jetzt fuer alle Bereiche (Zeitverlauf, Listentreffer).

## [0.57.12-rc12] - 2026-12-11 (Beta)

- IPv6-Dual-Stack: Container-Default auf `[::]:53` (Dual-Stack) geaendert, UDP funktioniert jetzt mit `network_mode: host` ohne manuelles `JUSTDNS_LISTEN`.
- Update-Pruefung: Registry-first statt GitHub-Tags-API als primaere Versionsquelle.
- Statistik-Seite: Blocklisten-Aufschluesselung im Donut-Chart.
- Statistik-Seite: Re-Render-Loop behoben (React Error #310).
- Build: verwaistes `#[derive(Deserialize)]` ueber Funktion entfernt.
- Session-Cookie: Secure-Flag wird gesetzt wenn Reverse-Proxy HTTPS signalisiert (`X-Forwarded-Proto: https`).

## [0.57.12-rc11] - 2026-12-11 (Beta)

- IPv6-Dual-Stack: UI-Schalter "IPv6 empfangen" funktioniert jetzt in Docker (Dockerfile-ENVs blockierten die Umschaltung).
- IPv6-Dual-Stack: Erststart mit `JUSTDNS_IPV6=true` setzt `listenIpv6` korrekt im Seed.
- IPv6-Dual-Stack: Start-Log zeigt den tatsaechlichen Listen-Status.
- Update-Pruefung: Docker-Registry (ghcr.io) als primaere Quelle statt GitHub-Tags-API; GitHub wird nur noch fuer Aenderungsprotokoll und Workflow-Status gefragt (0-1 statt 4-6 Aufrufe pro Pruefung).
- Statistik-Seite: Donut-Chart "Blocklisten" zeigt welche Blockliste wie oft gegriffen hat.
- Neuer Prometheus-Counter `justdns_blocked_by_list_total{list="..."}` (24 h, begrenzte Kardinalitaet).

## [0.57.12-rc10] - 2026-12-11 (Beta)

- Statistik-Seite: Zeitfenster-Auswahl (24h, 7d, 14d, 30d, eigener Zeitraum).
- Statistik-Seite: Flaechendiagramm mit Hover-Tooltips und Achsen.
- Statistik-Seite: Donut-Charts fuer Abfragetypen, Blockierungsgruende und Cache-Ratio.
- Statistik-Seite: Sparklines in KPI-Karten.

## [0.57.12-rc9] - 2026-12-11 (Beta)

- Statistik-Seite: neue Seite unter Statistik mit KPI-Karten (Anfragen, Block-Rate, Cache-Quote, aktive Geraete, Median-Latenz), Zeitverlauf, Abfragetyp-Verteilung, Blockierungsgrund-Aufschluesselung, Top geblockte Domains und Top-Geraete.
- Neue API-Endpunkte `GET /api/stats/query-types` und `GET /api/stats/block-reasons` fuer zeitfensterbasierte Aufschluesselungen.
- Neue Prometheus-Counter `justdns_queries_by_type_total`, `justdns_blocked_by_reason_total` und `justdns_nrd_hits_total`.

- HA-Cluster: Limit von 4 auf 8 Nodes erhoeht (MAX_PEERS 3 auf 7).
- HA-Cluster: Auto-Eviction nach 7 Tagen ohne erfolgreichen Sync. Peer wird automatisch per disconnect() entfernt, Depart-Broadcast an alle Partner. Der entfernte Knoten erkennt seinen Tombstone beim naechsten Start und geht in den abgeloesten Zustand.
- HA-Cluster: UI-Warnung ab Tag 3 offline mit Countdown bis zur automatischen Entfernung.
- HA-Cluster: HomeLab-Empfehlung (2 Nodes) im AddNode-Panel.
- Doku de+en: neues 8-Node-Limit, HomeLab-Empfehlung, Auto-Eviction erklaert.

## [0.57.12-rc8] - 2026-12-10 (Beta)

- Einbahn-Grenze v0.48.1: ha.json ist ab v0.48.1 versiegelt, ein Rollback auf v0.40.0 ist nicht mehr moeglich. Statt eines Fehlers erscheint eine Warnung.
- Cargo.lock korrigiert, Build mit `--locked` schlug fehl.

## [0.57.12-rc7] - 2026-12-10 (Beta)

- Neustart aus der Oberflaeche: ein Knoten laesst sich direkt auf der Zustand-Seite neu starten. Im Cluster kann die Hauptnode mehrere Knoten nacheinander oder gleichzeitig neu starten.
- Braucht eine Einstellung (z. B. IPv6-Listener) einen Neustart, erscheint nach dem Speichern ein Hinweis oben in der Oberflaeche.
- Die Suche (Strg+K) findet "Neustart" und oeffnet die Zustand-Seite.
- Neuer API-Endpunkt `GET /api/restart` (offene Neustarts) und `POST /api/restart` (Neustart ausloesen, nur Admin).
- Neuer Peer-Endpunkt `POST /api/ha/restart` (verschluesselt, nur von der Hauptnode).
- Fehlende Ports zieht das Sidecar jetzt von selbst nach, statt auf das nächste Update zu warten: Fehlt 80, 443 oder 9443 und ist der Port auf dem Host frei, legt es den Container im Leerlauf damit neu an: gleiches Image, gleiche Version, derselbe Weg wie beim Update samt Rückrollen, wenn der neue nicht gesund wird. Bisher landete der Port nur in der Override-Datei und wartete auf ein `docker compose up -d`. Jeder Port wird einmal versucht; `JUSTDNS_UPDATER_PORTFIX_AUTO=0` schaltet es ab.
- Der Hinweis zum Dashboard über HTTPS sagt jetzt ausdrücklich, dass ein Neustart nicht reicht, weder der des Containers noch der des Servers: Docker übernimmt Ports nur beim Anlegen. Dazu der Befehl `docker compose up -d` statt nur „neu anlegen“. Dieselbe Klarstellung in den Anleitungen.
- Zertifikate: Die Auswahl in der Karte Dashboard über HTTPS führte „Standard“ zweimal, einmal als leere Vorauswahl und einmal als das Zertifikat dieses Namens. Beide standen für dasselbe Zertifikat. Die leere Zeile ist weg, ohne eigene Wahl steht der Speicher-Standard im Feld.
- Updater: Das Volume mit dem Schlüssel für die verschlüsselten Dateien wird festgeschrieben. Ältere Compose-Dateien kennen `/keys` nicht, Docker hängt dort ein anonymes Volume ein, und ein `docker compose down` mit anschließendem `up -d` tauscht es gegen ein leeres: Der Knoten startete dann nicht mehr ("master.key missing ... but config.json is sealed with it"). Der Updater kopiert den Inhalt jetzt einmalig in das benannte Volume `justdns-keys`, ohne etwas zu überschreiben, und trägt den Mount in die `docker-compose.override.yml` ein. Das alte Volume bleibt unberührt liegen, eine selbst ergänzte Override-Datei wird nicht angefasst.
- Updater: Ein Bind oder ein benanntes Volume auf `/keys`, das in keiner Compose-Datei steht, wird genauso festgeschrieben, ohne Kopie. Benannte Volumes bekommen dabei ihre Deklaration in der Override-Datei, sonst wiese `docker compose` das ganze Projekt ab.
- Updater: Liegt im Zielvolumen schon ein anderer Schlüssel, etwa von einer zweiten Instanz auf demselben Host, bricht die Umstellung ab und schreibt nichts; der neue Schalter `JUSTDNS_KEYS_VOLUME` gibt der zweiten Instanz ein eigenes Volume.
- Updater: Die Override-Datei behält beim Neuschreiben alle Einträge, auch eigene Port-Schreibweisen (Host-Adresse, Bereiche) und eigene Mounts.
- Doku: Leitfaden "Verschlüsselung im Ruhezustand" erklärt die Umstellung, nennt die Fehlermeldung wörtlich und beschreibt den Weg von Hand, wenn ein Knoten schon steht.
- Doku: Die Anleitung für Cluster auf 0.57.12-rc1 bis -rc3 nannte den falschen Weg. Ein Follower kann sich nicht selbst aktualisieren, seine Update-Karte verweist nur auf die Hauptnode. Richtig ist: alles von der Hauptnode aus unter Einstellungen > Hochverfügbarkeit, dort je Node *Aktualisieren*, erst die Follower einen nach dem anderen, dann die Hauptnode. *Jetzt aktualisieren* auf der Hauptnode ist das Cluster-Update und bricht in diesen drei Versionen weiter ab.
- Updater: Grosse Versionsspruenge laufen jetzt in geprueften Stufen statt in einem Sprung. Der Updater zieht die naechste kompatible Zwischenversion, prueft sie und geht erst dann weiter. Ist eine Stufe rot, haelt er an und rollt zurueck. Der Stufenpfad kommt aus einem Manifest, das jede Version mitbringt; fehlt er, laeuft das Update wie bisher in einem Schritt.
- Benachrichtigungen: mehrere Methoden gleichzeitig (z. B. Webhook und E-Mail), einzeln ein- und ausschaltbar. Mail-Versand per SMTP mit STARTTLS/TLS, Testmail aus der Oberflaeche. Bestehende Webhook-Einstellungen bleiben.
- Cluster-Rejoin: ein Knoten, der das Cluster verlassen hat, kann jetzt sauber wieder beitreten. Drei Stellen behoben: der Grabstein-Vergleich war zu streng (>= statt >), der Beitritts-Handshake trug den alten Zeitstempel, und Roster-Grabsteine wurden nie aufgeraeumt (jetzt nach 30 Tagen).
- Updater: Konfliktmarker in der Sidecar-Startdatei aufgeloest, die beim Merge der Port- und Schluessel-Aenderungen stehen geblieben waren.

## [0.57.12-rc6] - 2026-12-10 (Beta)

- Der Tag-Schritt im Updater-Test brach wortlos ab, wenn kein Tag durch den Filter kam: Die Schleife liefert dann Status 1, und `bash -e` beendet den Schritt, bevor die eigentliche Meldung kommt. Betraf auch die ältere Filterzeile.

## [0.57.12-rc5] - 2026-12-10 (Beta)

- Doku: Ein Cluster, der auf 0.57.12-rc1, -rc2 oder -rc3 steht, kann sich nicht selbst aktualisieren, weil diese drei untereinander mit 401 antworten. Der Update-Leitfaden sagt jetzt, dass jede Node dort einmal einzeln aktualisiert werden muss, Follower vor der Hauptnode.
- Der Cluster-Test im Build läuft nicht mehr mit zwei Nodes unter 0.57.12-rc4, weil ein solches Paar unabhängig vom geprüften Stand mit 401 scheitert. Solange es keine zwei veröffentlichten Versionen ab rc4 gibt, wird der Test übersprungen und nennt den Grund.

## [0.57.12-rc4] - 2026-12-10 (Beta)

- Cluster: Update-Prüfung und das Holen der Anfragen anderer Nodes scheiterten mit 401. Die Härtung bindet das Peer-Token an Methode und Pfad, der Aufrufer prägte den Pfad aber samt Abfrageteil (`?target=…`), während der Endpunkt nur seinen festen Pfad kennt. Betroffen waren Cluster, in denen beide Nodes auf 0.57.12-rc1 oder neuer laufen: dort war das Cluster-Update nicht möglich und der Live-Feed zeigte nur die eigenen Anfragen. Tokens älterer Nodes gelten weiter.
- Zertifikate: Läuft der HTTPS-Listener, ist aber noch nie eine Anfrage über HTTPS angekommen, sagt die Seite das jetzt deutlich und nennt den fehlenden veröffentlichten Port. Vorher stand dort nur eine allgemeine Rückfrage, und wer auf Öffnen drückte, landete bei "nicht verfügbar".

## [0.57.12-rc3] - 2026-12-10 (Beta)

- Protokoll: Die Suche nach einem Gerätenamen findet wieder Treffer. Seit der Security-Härtung wurde der Suchbegriff an die Datenbank gereicht, die nur Domains und Adressen kennt, nicht die vergebenen Gerätenamen. Eine Suche nach einem Namen blieb dadurch leer, ausser es war zusätzlich ein Land- oder Netz-Filter gesetzt.
- Protokoll: Scheitert der Lesezugriff auf die Datenbank, steht das jetzt als Warnung im Journal. Bisher zeigte die Seite wortlos eine leere Liste, ununterscheidbar von "nichts gefunden".
- Die JustDNS-CA wird überall als dieselbe gezeigt. Verwaltet wird sie unter Einstellungen > Zertifikate, mit Laufzeit, Fingerabdruck und den ausgestellten Zertifikaten. JustPort und JustHome zeigen statt eines eigenen Blocks dieselbe CA mit Name und Fingerabdruck, so dass nicht länger der Eindruck zweier verschiedener CAs entsteht. Es gibt weiterhin eine CA je Instanz, nichts wird ausgetauscht, bereits installierte CAs bleiben gültig.
- Jedes erzeugte Zertifikat zeigt den Fingerabdruck der CA, die es ausgestellt hat.
- Die CA lässt sich an jeder Stelle als `.crt` und als `.pem` laden, auch bei den einzelnen Zertifikaten. Bisher gab es beide Formate nur unter Module.
- Updater: Ein auf dem Host belegter Port kostet nur noch sich selbst. Bisher ließ ein fremder Dienst auf 80 oder 443 den Container ohne alle Ports starten und setzte einen Marker, der auch den Dashboard-Port 9443 für immer ausschloss. Jetzt fliegt genau der belegte Port heraus, der Rest bleibt veröffentlicht, und der abgelehnte steht in `/data/update/ports-declined`. Ein alter Marker gilt nur noch für 80 und 443, 9443 bekommt eine neue Chance.
- Updater: Fehlt ein Port und ist er auf dem Host frei, wird er auch im Leerlauf in die `docker-compose.override.yml` eingetragen, nicht erst beim nächsten Versionssprung. Ein `docker compose up -d` legt den Container dann mit dem Port neu an.
- Updater: Compose-Dateien mit den Namen `compose.yaml`, `compose.yml` und `docker-compose.yaml` werden gefunden. Bisher zählte nur `docker-compose.yml`, alles andere galt als Installation ohne Compose, also ohne Port-Nachtrag und ohne festgeschriebene Version in der `.env`.
- Updater: Fehlende Ports kommen auch bei einer Installation ohne Compose-Datei dazu (`docker run`, Portainer), weil das Update den Container ohnehin neu anlegt.

## [0.57.12-rc2] - 2026-12-10 (Beta)

- Netzwerk: neuer Schalter *IPv6 empfangen* unter Einstellungen > Netzwerk > Zugriff. Bindet alle Listener auf `[::]` (Dual-Stack) statt `0.0.0.0`, sodass reine IPv6-Geräte JustDNS direkt erreichen. Neustart nötig. Explizite `JUSTDNS_*_LISTEN`-Umgebungsvariablen haben Vorrang.
- Zustand: IPv6-Badge in der Listener-Reihe. Warnung wenn IPv6 empfangen aktiv aber kein Host-Netzwerk erkannt.

## [0.57.12-rc1] - 2026-12-09 (Beta)

- Security-Härtung: 16 Findings aus Security-Audit behoben (4 High, 12 Medium).
- HA: Nur die Hauptnode darf Config-Push, Update und Drain auslösen. Sync-Key braucht mindestens 32 Zeichen mit gemischten Zeichenklassen, neuer Endpunkt generiert einen sicheren Schlüssel. Plaintext-Downgrade von ha.json blockiert. Peer-Auth-Token enthält jetzt Methode und Pfad (Replay-Schutz). Roster-URLs gegen Metadata-/Link-Local-Adressen validiert.
- Auth: MFA-Neueinrichtung verlangt Passwort + TOTP + Session-Binding. MFA-Deaktivierung braucht ebenfalls TOTP-Code. API-Tokens erfassen letzten Verwendungszeitpunkt. Token-Widerruf löscht zugehörige Sessions.
- DNS: SSRF-Schutz für Forwarding-Ziele (private IPs nur für Admins). net_guard blockiert Private/Loopback. EDNS-Amplification auf 4096/512 begrenzt. Per-IP UDP-Buckets und TCP-Deadline gegen DNS-Flooding. Cache Byte-Budget und RRset-Cap.
- Listen: Subscription-URL-Pfade in Logs/API geschwärzt.
- Abhängigkeit: serde_json 1.0.157 (RUSTSEC-2026-0650).

## [0.57.11-rc1] - 2026-12-09 (Beta)

- Übersicht: *Aktivste Geräte* zeigt für Geräte ohne eigenen Namen den PTR-Namen aus Conditional Forwarding, wie das Protokoll. Bisher stand dort nur die IP.
- Conditional Forwarding: Regeln, die Gerätenamen liefern, tragen in der Liste das Abzeichen *Namen*.
- Conditional Forwarding: Eine Domain-Regel mit Ziel-Server im eigenen Netz bietet *Auch Gerätenamen holen* an. Eingeschaltet legt JustDNS beim Speichern zusätzlich die Netz-Regel für das /24-Netz des Servers an. Fehlt, wenn es für das Netz schon eine Netz-Regel gibt.

## [0.57.10] - 2026-12-09

- Dashboard über HTTPS gilt im HA-Cluster für alle Nodes: Schalter, Zertifikat und HTTP-Umleitung kommen von der Hauptnode, bisher galt die Einstellung nur je Node und ließ sich auf Followern gar nicht ändern. Die Umleitung greift auf einer Node erst, wenn sie dort einmal über HTTPS geöffnet wurde, ein nicht veröffentlichter Port 9443 sperrt also niemanden aus. Ältere Nodes behalten ihre eigene Einstellung, bis sie aktualisiert sind.
- Dashboard über HTTPS: Die Karte nennt jetzt die Ports für einen eigenen Reverse-Proxy, 8080 für HTTP und 9443 für HTTPS, und sagt ausdrücklich, dass 80 und 443 dem Modul-Webserver gehören. Dazu der Hinweis auf `X-Forwarded-Proto` und auf die Ersteinrichtung hinter einem Proxy.
- Cluster-Beitritt über eine HTTPS-Adresse: Knoten prüfen untereinander das Zertifikat nicht mehr. Wer das Dashboard über HTTPS offen hat, trägt die HTTPS-Adresse ein und der Beitritt läuft, statt am unbekannten Zertifikat der JustDNS-CA zu scheitern. `http`-Adressen bleiben unverändert. Gilt nur für Verbindungen zwischen Knoten; JustACME, Listen, Benachrichtigungen und Updates prüfen weiter.

## [0.57.10-rc1] - 2026-12-09 (Beta)

- Dashboard über HTTPS gilt im HA-Cluster für alle Nodes: Schalter, Zertifikat und HTTP-Umleitung kommen von der Hauptnode, bisher galt die Einstellung nur je Node und ließ sich auf Followern gar nicht ändern. Die Umleitung greift auf einer Node erst, wenn sie dort einmal über HTTPS geöffnet wurde, ein nicht veröffentlichter Port 9443 sperrt also niemanden aus. Ältere Nodes behalten ihre eigene Einstellung, bis sie aktualisiert sind.

## [0.57.9] - 2026-12-09

- JustHome: Portale können über HTTPS laufen. Schalter *HTTPS mit lokalem Zertifikat* in den Portal-Einstellungen, Zertifikat von der JustDNS-CA (dieselbe wie bei JustPort), automatisch erneuert. HTTP leitet dann auf HTTPS weiter, CA-Download in den Portal-Einstellungen, Karte zeigt *HTTPS*. Schalter synchronisiert im HA-Cluster, ältere Nodes reichen ihn weiter.
- Doku JustHome: falscher Hinweis entfernt, ein eigenes Zertifikat beim Modul-Webserver bringe HTTPS für `home.justdns`. Neuer Abschnitt zu HTTPS mit lokalem Zertifikat.

## [0.57.8] - 2026-12-09

- Dashboard über HTTPS: Die Karte sagt jetzt, dass Port 9443 veröffentlicht sein muss, wenn der Listener läuft, die Seite aber nicht über HTTPS geöffnet ist. *Läuft auf Port 9443* meint den Container, nicht die Erreichbarkeit von außen.
- Updater ergänzt beim Update auch Port 9443, bisher nur 80 und 443. Wer vor der Einführung installiert hat, bekommt das Dashboard über HTTPS damit ohne Handarbeit erreichbar. Bei belegtem Port startet der Container wie bisher ohne die Ports. Die eigene `docker-compose.yml` wird nie geschrieben, in der Override-Datei nur angehängt, und eine von Hand ergänzte Override-Datei bleibt unangetastet.
- Doku: Verschlüsseltes DNS und Hochverfügbarkeit erklären DoH mit zwei Nodes (Browser nehmen eine URL, Ausweichen über DoH-Vorlage je Server unter Windows 11), warum DoH nicht hinter einen Reverse Proxy gehört, und einen Proxy-Eintrag je Node fürs Dashboard.

## [0.57.7] - 2026-12-09

- Nur private Netzwerke bei einer Neuinstallation an: JustDNS weist Anfragen von öffentlichen IP-Adressen ab Werk mit REFUSED ab. Bestehende Installationen behalten ihre Einstellung, ein absichtlich öffentlicher Resolver fällt durch ein Update nicht aus.
- README: Schnellstart nennt jetzt `https://<host>:9443` statt `http://<host>:8080`, die Einzelcontainer-Befehle veröffentlichen Port 9443, Variable `JUSTDNS_WEB_HTTPS_LISTEN` ergänzt.
- Doku Verschlüsseltes Client-DNS: Hostname gehört in den Router, nicht als Rewrite in JustDNS, sonst hängt der verschlüsselte Zugang an der unverschlüsselten Auflösung durch dieselbe Instanz. Neuer Abschnitt zu DoH über ein Zertifikat mit IP-Adresse, ganz ohne Namensauflösung.

## [0.57.6] - 2026-12-09

Alles aus den Betas 0.57.6-rc1 bis 0.57.6-rc5 in einer stabilen Version.

- **Eigene Blockseite entfernt**: Einstellung, Modi, Server und Seite sind weg. Ein geblockter Name wird wieder mit Null-IP oder NXDOMAIN beantwortet, wie unter *Antwort auf geblockte Domains* eingestellt. Die Zugangsanfragen fallen mit weg, samt Seite und Warteschlange.
- Der gemeinsame Webserver auf Port 80 und 443 bleibt und heißt jetzt **Modul-Webserver**: JustHome liefert dort seine Seiten aus, JustPort seinen Reverse-Proxy. Er läuft, sobald ein Portal oder ein Webseiten-Name eingetragen ist.
- Neue Einstellungs-Kategorie **Modul-Webserver**: Adresse dieser Node, Zertifikat für Port 443 und der Schalter für einen eigenen Reverse-Proxy. Vorher lagen diese Felder unter *Blockseite*; bestehende Werte bleiben erhalten.
- **Schutz aufgeräumt**: Schalter *Werbung & Tracker blocken* und *Malware blocken* entfernt, samt eingebauter Listen. Geblockt wird nur noch über hinterlegte Listen (eigene Liste und Abos), ohne Liste wird alles aufgelöst. Die Übersicht sagt *filtert noch nicht*, solange keine Blockliste hinterlegt ist, und verlinkt die fertigen Listen.
- **CNAME-Cloaking entlarven** prüft CNAME-Ziele nur noch gegen hinterlegte Blocklisten und blockt während einer Pause nicht noch einmal.
- **Neuinstallation läuft gleich über HTTPS**: Dashboard auf Port 9443, HTTP auf 8080 leitet dorthin um. Bestehende Installationen bleiben, wie sie eingestellt sind.
- Einstellungen > Netzwerk: neuer Schalter **Nur private Netzwerke**. Aktiviert beantwortet JustDNS nur Anfragen aus privaten IP-Bereichen (RFC 1918, RFC 4193, Loopback, Link-Local), öffentliche Quell-IPs bekommen REFUSED. Verhindert Missbrauch als offener Resolver.
- Neuer **MCP-Server** (lesender Zugriff auf die JustDNS-API über stdio), mit Hinweis auf der Konto-Seite und Suche per Strg+K.
- Hochverfügbarkeit: Tombstones entfernter Nodes erscheinen nicht mehr unter `/api/nodes`. Ältere Nodes im gemischten Cluster bekommen die entfallenen Schalter als aus geliefert, damit die Abgleich-Prüfsummen wieder stimmen.
- Alte Einstellungen laden weiter: `blockAdsTrackers`, `blockMalware` und `blockPage` entfallen beim nächsten Speichern, Adresse, Zertifikat und Reverse-Proxy-Schalter bleiben erhalten.
- API: `/api/access-requests` entfernt; `lists.ads` und `lists.malware` aus `GET /api/diag`, Metrik `justdns_list_entries` ohne diese beiden Listen; `/api/node-config` nennt die Felder `serverIpv4` und `serverIpv6` (alte Namen werden weiter angenommen); Zertifikats-Verwendung meldet `portal`.
- Umgebungsvariablen `JUSTDNS_PORTAL_HTTP_LISTEN` und `JUSTDNS_PORTAL_HTTPS_LISTEN`; die alten Namen gelten weiter. `JUSTDNS_ACCESS_PATH` entfällt.
- System & Diagnose: Bereich `blockpage` heißt jetzt `portal`, bestehende Einträge bleiben lesbar.
- Doku: Anleitungen zu Blockseite und Zugangsanfragen entfernt, neuer MCP-Guide, alle übrigen Anleitungen und READMEs angepasst.

## [0.57.6-rc5] - 2026-12-09 (Beta)

- Einstellungen > Netzwerk: neuer Schalter **Nur private Netzwerke**. Aktiviert beantwortet JustDNS nur Anfragen aus privaten IP-Bereichen (RFC 1918, RFC 4193, Loopback, Link-Local), öffentliche Quell-IPs bekommen REFUSED. Verhindert Missbrauch als offener Resolver.

## [0.57.6-rc4] - 2026-12-09 (Beta)

- Neuinstallation: Dashboard läuft gleich über HTTPS auf Port 9443, HTTP auf 8080 leitet dorthin um. Bestehende Installationen bleiben, wie sie eingestellt sind.
- Schutz: Schalter **Werbung & Tracker blocken** und **Malware blocken** entfernt, samt eingebauter Werbe- und Malware-Liste. Geblockt wird nur noch über hinterlegte Listen (eigene Liste und Abos), ohne Liste wird alles aufgelöst.
- **CNAME-Cloaking entlarven** prüft CNAME-Ziele nur noch gegen hinterlegte Blocklisten.
- Geräte und Gruppen: Listen `ads` und `malware` nicht mehr im Richtlinien-Editor, alte Einträge werden ignoriert.
- Alte Einstellungen mit `blockAdsTrackers` / `blockMalware` laden weiter, die Felder entfallen beim nächsten Speichern.
- Übersicht: eigener Zustand **filtert noch nicht**, solange keine Blockliste hinterlegt ist, mit Link zu den fertigen Listen.
- CNAME-Prüfung blockt während einer Pause nicht noch einmal, wenn der Name die Namensprüfung schon passiert hat.
- Hochverfügbarkeit: ältere Nodes im gemischten Cluster bekommen die alten Schalter als aus geliefert, damit sie die eingebauten Listen abschalten und die Abgleich-Prüfsummen wieder stimmen.
- API: `lists.ads` und `lists.malware` aus `GET /api/diag` entfernt, Metrik `justdns_list_entries` ohne `list="ads"` / `list="malware"`.
- Doku: README, Doku-Übersicht, Listen, Einstellungen, Richtlinien, Dienste blocken, Zugangsanfragen, Protokoll, Metriken, Zertifikate, Einrichtung, Docker.

## [0.57.5] - 2026-12-08

- Konto-Menü: Token-Anzahl und Sprachumschalter ragen nicht mehr rechts aus dem Menü, das Menü wächst mit der breitesten Zeile, lange Einträge brechen auf schmalen Bildschirmen um.

## [0.57.4] - 2026-12-08

- Zertifikate: eine JustDNS-CA je Cluster für JustPort und den Zertifikatsspeicher. Erzeugte Zertifikate (inkl. Standard) daraus ausgestellt, Laufzeit nach öffentlichem Maximum (200 Tage, später 100/47) statt bis zum Jahr 4096, automatisch erneuert bei einem Drittel Restlaufzeit.
- Zertifikate: Typ „Selbstsigniert“ heißt jetzt „JustDNS-CA“, „CA herunterladen“ liefert die JustDNS-CA. Kein CA-Schlüssel mehr je Zertifikat.
- Migration: eine auf `.justdns` beschränkte CA wird einmalig auf dem Hauptnode ersetzt, Geräte installieren die neue CA erneut. Erzeugte Zertifikate werden automatisch neu ausgestellt, hochgeladene und JustACME-Zertifikate bleiben unverändert.
- Hinweis: die JustDNS-CA ist nicht mehr auf `.justdns` beschränkt, nur auf eigenen Geräten installieren.
- HA: DoT/DoH und Blockseite laden ein per Cluster-Abgleich geändertes Zertifikat sofort neu.
- Zertifikate: Symbole in der Liste überlappen den Namen nicht mehr.
- Doku: Zertifikate, verschlüsseltes DNS, JustPort.

## [0.57.3] - 2026-12-08

- Zustand: Container-RAM ohne sichtbare Grenze wieder mit Balken wie die Festplatte, gemessen an der Spitze (Spitze bei 80 %), Hinweis darunter.

## [0.57.2] - 2026-12-08

- Zustand: Docker-Container ohne Limit zeigen nicht mehr den RAM des Hosts als Grenze (0.57.1 zeigte z. B. 31 GB statt der 4 GB des LXC). Grenze nur noch aus Docker-Limit, direkt im LXC/am Host oder per LXCFS eingehängtem `/proc/meminfo`; sonst nur Verbrauch, ohne Balken, mit Link zur Doku.
- Doku: Zustand, RAM-Grenze im Container sichtbar machen (`mem_limit` oder `/proc/meminfo` des LXC).
- README: Einsatz von KI, Code immer von den Entwicklern geprüft.

## [0.57.1] - 2026-12-08

- Zustand: Container-RAM ohne Docker-Limit jetzt gegen den sichtbaren RAM (im LXC der des LXC, sonst der des Hosts) statt gegen die Spitze. Text „von X verfügbar, kein Container-Limit“, Warnung ab 85 % auch dort.
- Doku: Zustand.

## [0.57.0] - 2026-12-08

Alles aus den Betas 0.57.0-rc1 bis 0.57.0-rc35 in einer stabilen Version.

- Neu: Reiter **Module** mit allen Modul-Schaltern. Jedes neue Modul startet aus, beim Update ist nichts zu tun.
- Neues Modul **JustZone**: eigene Zonen im Heimnetz (z. B. `home.arpa`) mit Wildcards, A/AAAA, CNAME, TTL je Eintrag
  und Eintragstyp **Weiterreichen**. Feld „Name testen“, im Cluster je Zone abgeglichen, Teil des Backups.
- Neues Modul **JustPort**: kurze Namen wie `kino.justdns` für Dienste im Heimnetz (Webseite, Minecraft per SRV,
  Sonstiges). Mit eigener Domain und Zertifikat als Reverse-Proxy mit HTTPS, WebSocket, Zugriffsliste, Anmeldung
  (JustDNS-Login mit MFA und erlaubten Konten oder Basic-Auth), Header-Regeln und Limits. Lokale JustDNS-CA für
  `https://name.justdns` (nur `.justdns`, einmal je Gerät installieren, im Cluster eine CA für alle Nodes).
- Neues Modul **JustConnect**: SSH zu Geräten im Heimnetz direkt im Browser, nur mit JustDNS-Benutzern, Rechte je
  Ordner, Ed25519-Schlüssel oder Passwort verschlüsselt gespeichert, Host-Key-Prüfung, optional zweiter Faktor.
- Neues Modul **JustACME**: Zertifikate von Let's Encrypt oder ZeroSSL per DNS-01, auch Wildcards (Cloudflare, deSEC,
  Hetzner, RFC 2136). Auto-Erneuern 30 Tage vor Ablauf, nur die Hauptnode bestellt, Entfernen widerruft bei der CA.
  Zertifikate auch für Rewrites, JustZone und JustPort wählbar.
- Dashboard über **HTTPS** auf eigenem Port 9443 (Docker: `9443:9443/tcp` veröffentlichen), Umleitung von HTTP optional.
- Neu: **rekursive Auflösung** ab den Root-Servern mit eigener DNSSEC-Prüfung, standardmäßig aus, Ausweichen auf die
  Upstreams als eigener Schalter. Lokale Namen gehen nie an die Root-Server.
- Eigene Upstream-Resolver: DoT nur mit Hostnamen, DoH mit URL und eigenem Pfad, IP optional. Port in
  `JUSTDNS_UPSTREAMS` bleibt erhalten.
- Speicher: deutlich weniger RAM. Block-Feeds teilen sich eine Tabelle, Protokoll-Datenbank mit kleinerem Budget,
  Speicher geht regelmäßig ans System zurück.
- Freigaben greifen gegen jede Sperrquelle (Phishing, NRD, CNAME-Uncloaking, Response-IP-Filter), AdGuard-Schreibweise
  `@@||example.com^` überall verstanden. Freigaben je Gerät und Gruppe sichtbar und entfernbar.
- Neue Seite **Zustand**: Container-RAM, Container-Festplatte, CPU, Upstreams, Listen und Updater je Knoten, im Cluster
  alle Knoten. Warnung, wenn `/data` in keinem Volume liegt.
- Hochverfügbarkeit aufgeräumt: Tabs Nodes, Verlauf & Diagnose, Werkzeuge. Das Cluster-Update läuft über
  **System & Diagnose**. Verbindungstest und HA-Diagnosepaket entfernt, das Support-Bundle enthält den HA-Teil.
- Updates: Hinweis „Updater einmal erneuern“ mit Befehl zum Kopieren. Health prüft den eigenen DNS-Listener, ein Update
  ohne funktionierendes DNS oder ohne erreichbare Upstreams wird zurückgerollt. Version wird aus dem Image gelesen (NAS
  mit fester `APP_VERSION`). Alte Images werden aufgeräumt.
- Protokoll: **Herunterladen** als TXT, CSV oder JSON Lines, Markierung „rekursiv“, Entscheidungsweg nennt JustZone.
- System & Diagnose: Knopf **Erledigt** bei aktuellen Problemen, Fehleingaben nur noch im Audit-Log.
- JustHome: Gruppen frei auf einem Raster mit 12 Spalten, Breite je Gruppe, Schalter „Erreichbarkeit prüfen“.
- Oberfläche: schneller (Seiten laden erst beim Öffnen, kleineres Start-Paket), Konto-Menü rechts oben, rund 560
  deutsche Texte überarbeitet und Begriffe vereinheitlicht.
- Cache: Einstellung „TTL geblockter Antworten“ (Standard 10 Sekunden), NXDOMAIN und NODATA mit SOA.
- Sicherung enthält jetzt auch Benutzerkonten, JustConnect, JustACME, Zonen und JustPort.
- Cluster: neue Sammlungen werden von älteren Nodes durchgereicht. Für JustZone mit Weiterreichen, JustPort mit Proxy
  und das Raster in JustHome zuerst alle Nodes aktualisieren.
- Wartung: hickory 0.26.4, zip 9.9.
- Doku: neue Anleitungen JustZone, JustPort, JustConnect, JustACME, Rekursive Auflösung und Zustand, alle übrigen ergänzt.

## [0.57.0-rc35] - 2026-12-08 (Beta)

- Hochverfügbarkeit: Reiter **Cluster-Update** entfernt. Das Cluster-Update läuft nur noch über **System & Diagnose** (**Cluster aktualisieren**).
- Hochverfügbarkeit > Werkzeuge: **Verbindung testen** und **Diagnose-Paket** entfernt, samt `POST /api/ha/test`, `GET /api/ha/diagnostics` und `GET /api/ha/peer-diag`. Das Support-Bundle unter System & Diagnose enthält den HA-Teil weiterhin.
- Doku: Hochverfügbarkeit, Updates, Raspberry Pi.
- Neue Seite **Zustand**: Container-RAM (cgroup, nicht Host), Container-Festplatte, CPU, Upstreams, Listen, Version, Updater je Knoten. Cluster: alle Knoten über den Abgleich.
- Updater-Status: Läuft, Veraltet, Kein Lebenszeichen, Nicht eingerichtet. Befehl zum Kopieren + Doku-Link, kein Startbefehl bei „Kein Lebenszeichen“.
- Warnung, wenn `/data` in keinem Volume liegt (Daten gingen beim Update verloren).
- Aktualisieren weiter nur unter **System & Diagnose**. Kacheln von dort nach Zustand, Läuft seit + Updater aus **Hochverfügbarkeit** entfernt.
- Neu: `GET /api/cluster/health`.
- Doku: Zustand, Updater von Hand erneuern, Updater meldet sich nicht.

## [0.57.0-rc34] - 2026-12-07 (Beta)

- JustPort: **Erlaubte Konten** beim JustDNS-Login ist jetzt eine Liste aller Konten der Instanz zum Anklicken statt eines Textfelds. Nichts gewählt = jedes Konto. Gelöschte, noch gespeicherte Konten stehen als „gelöscht“ da und lassen sich abwählen.
- Doku: JustPort.

## [0.57.0-rc33] - 2026-12-07 (Beta)

- Rekursives DNS: keine `exceeded max validation depth` Fehler mehr im Protokoll, z. B. bei `mtalk.google.com` (DNSSEC-Prüfung lief bei unsignierten Unterzonen wie `l.google.com` im Kreis).
- Rekursives DNS: `www.apple.com` löst wieder auf (scheiterte vorher am Rekursionslimit).
- hickory 0.26.4.
- JustPort: Anmeldung mit JustDNS-Login auf `name.justdns` und eigener Domain klappt wieder (Meldung „Von hier aus ist kein Zugriff auf diese Seite erlaubt.“). Anmeldeseiten senden `Referrer-Policy: same-origin` statt `no-referrer`.
- JustPort: „target not reachable“ schreibt den Grund jetzt als Warnung ins Protokoll.
- JustPort: Schalter **Zertifikat des Ziels prüfen** zusätzlich direkt unter dem Ziel, sobald es mit `https://` beginnt.

## [0.57.0-rc32] - 2026-12-07 (Beta)

- Deutsche Oberfläche: rund 560 Texte überarbeitet, holprige Übersetzungen und Grammatik korrigiert.
- Einheitliche Begriffe: geblockt, Blockliste, Blockseite, Freigabe, Freigabeliste, synchronisieren, aktualisieren, Zwei-Faktor-Anmeldung, Upstream-Server, Backup, Malware.
- Umbenannt: **Block/Allow** heißt **Block- & Freigabelisten**, **Blockierte Dienste** heißt **Dienste blocken**, **Freigaben** heißt **Zugangsanfragen**.
- Übersicht: doppelter Punkt am Satzende entfernt.
- Doku: deutsche Anleitungen an die neuen Begriffe angepasst.
- Seitenanalyse: **Freigeben** fragt jetzt, ob nur für das Gerät oder für alle.
- Listen: Freigaben einzelner Geräte und Gruppen stehen in der Karte **Freigegeben** und lassen sich per ✕ entfernen.
- API: `DELETE /api/clients/allow` mit `target` oder `group` und `domain`, Audit `clients.allow.remove`.
- Doku: Listen.
- JustPort: **HTTPS mit lokalem Zertifikat** bei **Nur im Heimnetz**. `https://name.justdns` läuft als Reverse-Proxy mit allen Proxy-Einstellungen (Header, Host, Zugriffsliste, Anmeldung, Limits, WebSocket), `http://` leitet auf HTTPS um. Passt für Dienste, die im Heimnetz HTTPS brauchen, etwa Vaultwarden.
- JustDNS-CA für `.justdns`: einmal auf jedem Gerät installieren (Download `.crt`/`.pem` auf der JustPort-Seite, Installationsschritte je System). P-256, 10 Jahre, Name Constraint nur `.justdns`, keine IP-Adressen. Warnung ab einem Jahr vor Ablauf, **Neue CA erstellen** ersetzt sie.
- Zertifikat je Kurzname von dieser CA, Laufzeit am öffentlichen Maximum (CA/B SC-081: 200 Tage, ab 15.03.2027 100, ab 15.03.2029 47), automatische Erneuerung bei einem Drittel Restlaufzeit.
- Cluster: eine CA für alle Nodes, erstellt von der Hauptnode, samt Schlüssel verschlüsselt abgeglichen (Sammlung `localCa`). Schalter je Eintrag in Sammlung `justportLocalTls`, ältere Nodes reichen beides weiter und leiten wie bisher per `302` um.
- HTTP bei einem geschützten Eintrag ohne fertiges Zertifikat: `503` statt Umleitung, `421` bei unpassender HTTPS-Anfrage. Unlesbare CA-Dateien bleiben als `.broken-<Zeit>` erhalten, sobald **Neue CA erstellen** sie ersetzt.
- Daten: neuer Ordner `local-ca` im Datenverzeichnis (`JUSTDNS_LOCAL_CA_DIR`), Feld `localTls` im Eintrag.
- API: `GET /api/justport/local-ca`, `GET /api/justport/local-ca/justdns-ca.crt|.pem`, `POST /api/justport/local-ca/rotate`. Audit `justport.ca`.
- Doku: JustPort, Docker, Backup.

## [0.57.0-rc31] - 2026-12-07 (Beta)

- JustACME: Entfernen widerruft das Zertifikat zuerst bei der CA (Let's Encrypt, ZeroSSL) und löscht es dann aus dem Zertifikatsspeicher. Widerruf über das ACME-Konto (Grund cessationOfOperation), Ausweichweg Zertifikatsschlüssel. CA nicht erreichbar: Abbruch mit Fehler, **Ohne Widerruf löschen** als Ausweg. Abgelaufene ohne Widerruf.
- Zertifikate: Löschen eines JustACME-Zertifikats ohne Auftrag widerruft es ebenfalls, CA aus dem Aussteller.
- API: `DELETE /api/acme/orders/{id}` und `DELETE /api/certs/{id}` mit optional `?force=true`, `502` bei fehlgeschlagenem Widerruf. Audit-Detail `revoked`, `not revoked`, `expired`.
- Doku: JustACME, Zertifikate.
- Protokoll: Detail-Feld rechts beginnt bündig mit der Tabelle.
- Cluster: bricht das Übernehmen eines Syncs mittendrin ab (z. B. Schreibfehler im Store), werden durchgereichte
  Einträge nicht mehr clusterweit gelöscht. Betrifft Einträge, die nach einem Update lesbar werden, und Einträge
  eines neueren Nodes, die dieser Stand nicht lesen kann. Nächster Sync übernimmt sie.
- JustZone: neuer Eintragstyp **Weiterreichen**. Die Zone beantwortet den Namen nicht, er geht den normalen Weg mit Conditional Forwarding, Sperrlisten und Upstream. Ein exakter Eintrag schlägt die Wildcard (`mail` reicht trotz `*` weiter), `*.cdn` reicht alle Namen unter `cdn` weiter.
- Ein CNAME auf einen Namen mit Weiterreichen löst sein Ziel beim Upstream auf und trägt die Marke **ungefiltert**.
- Name testen zeigt, welcher Eintrag weiterreicht.
- Cluster: ältere Nodes können eine Zone mit Weiterreichen nicht lesen, zuerst alle Nodes aktualisieren.
- Doku: JustZone-Anleitung.

## [0.57.0-rc30] - 2026-12-07 (Beta)

- JustPort: Seite neu aufgebaut in drei Schritten: Ziel mit Live-Prüfung, öffnen nur im Heimnetz oder mit eigener Domain und HTTPS, Proxy-Einstellungen als eingeklappte Zeilen mit Zusammenfassung.
- Proxy-Einstellungen je Eintrag mit eigener Domain:
  - Wer darf rein: alle oder nur bestimmte Netze (IP, CIDR) und Gerätegruppen, Rest `403`.
  - Anmeldung: JustDNS-Login (Seite unter `/.justport/login`, MFA, erlaubte Konten) oder Basic-Auth (Passwort nur als Argon2id-Hash). Drosselung wie beim Dashboard, Audit `port.login`. Login-Cookie bzw. Basic-Auth-Header gehen nicht ans Ziel, das Ziel kann das Login-Cookie nicht setzen. Passwort-/MFA-Reset beendet die Anmeldung.
  - Header ans Ziel: `Host` = Domain oder Ziel-Adresse, eigene Header setzen/entfernen.
  - Antwort-Header: Vorlagen für `Strict-Transport-Security`, `X-Frame-Options`, `Referrer-Policy`, `X-Content-Type-Options`, `Content-Security-Policy`, dazu eigene.
  - Verbindung: WebSocket-Schalter, Zertifikat des Ziels prüfen, Antwortfrist, Leerlauf, max. Upload (`413`).
- Einträge ohne Einstellungen verhalten sich wie bisher, nur Pfade unter `/.justport/` sind auf jeder eigenen Domain reserviert.
- Zugriffsliste prüft immer die Adresse der Verbindung, `X-Forwarded-For` zählt nicht.
- Cluster: Einstellungen in eigener Sammlung `justportProxy`, HTTPS geschützter Einträge in `justportGatedCert`. Ältere Nodes liefern geschützte Domains nicht aus, alle Nodes aktualisieren.
- Doku: JustPort-Guide.

## [0.57.0-rc29] - 2026-12-07 (Beta)

- JustACME, Konto: Kachel je CA mit Zustand (Bereit, Nicht geprüft, Fehler, Zugangsdaten fehlen), Häkchen für Zugangsdaten, Kontoschlüssel, Registrierung und Zertifikate.
- **Jetzt prüfen** legt das Konto sofort bei der CA an, Antwort der CA in der Kachel, Audit `acme.account.check`. ZeroSSL: **Speichern und prüfen**.
- Neue EAB-Zugangsdaten legen ein neues ZeroSSL-Konto an.
- Fix ZeroSSL: längere Wartezeiten (Request 120 s, Prüfung 10 min, Ausstellung 15 min), vor dem Ausstellen auf `ready` warten. Let's Encrypt unverändert.
- Zertifikat anlegen: Namen ohne Zone beim DNS-Anbieter (z. B. Tippfehler) werden sofort abgelehnt.
- Neue API-Route `POST /api/acme/accounts/{ca}/check`, `GET /api/acme` liefert `accounts`. Kontostatus node-lokal in `justacme.json` (`accountStatus`), alte Dateien unverändert ladbar.

## [0.57.0-rc28] - 2026-12-07 (Beta)

- System, Aktuelle Probleme: Knopf **Erledigt** je Zeile (Admin, node-lokal), Audit-Eintrag `support.ack`. Tritt der Fehler wieder auf, erscheint er erneut.
- Fehleingaben (falsches Passwort, falscher MFA-Code, ungültige Eingabe) nicht mehr als Problem, nur im Audit-Log. Anmelde-Drosselung bleibt als eigenes Problem stehen.
- Fix: fehlgeschlagenes `token.create` blieb stehen, späteres erfolgreiches Anlegen räumt es jetzt ab.
- Fehler aus der Oberfläche: Steuerzeichen und Zeilenumbrüche entfernt, meldendes Konto steht dabei.
- Neue API-Route `POST /api/support/problems/ack` (nur Admin).
- JustPort: eigene Domain mit Zertifikat läuft jetzt über einen kleinen Reverse-Proxy statt `302`-Weiterleitung.
  Adresszeile bleibt die eigene Domain, IP und Port des Ziels bleiben verborgen, WebSockets laufen mit.
- Ziel per HTTP oder HTTPS, Zertifikat des Ziels wird nicht geprüft (selbst signiert im Heimnetz geht).
- `Host` = eigene Domain, dazu `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Host`; Weiterleitungen des Ziels
  auf seine eigene Adresse werden auf die Domain umgeschrieben.
- `http://` der eigenen Domain und die Kurzadresse `.justdns` leiten auf `https://` der Domain um, nur solange das
  Zertifikat ausgeliefert wird.
- Zielnamen über JustDNS aufgelöst, Startpfad nur für Seitenaufrufe von `/`, Grenzen für Ziel-Verbindungen und
  WebSocket-Tunnel.
- Hinweis: über den Proxy erreicht jedes Gerät mit Zugang zu Port 443 das Ziel.
- Einträge ohne eigene Domain unverändert (`302`).
- Doku: JustPort-Guide.

## [0.57.0-rc27] - 2026-12-07 (Beta)

- Protokoll: Knopf **Herunterladen**. Zeitraum 1, 2 oder 4 Stunden oder frei in Minuten, Formate TXT, CSV (Semikolon
  oder Komma, UTF-8 mit BOM) und JSON Lines, optional gzip. Aktive Filter optional, Standard komplettes Protokoll.
  Höchstens 24 Stunden und 1.000.000 Zeilen, gestreamt, ein Download zur Zeit, höchstens 20 je Benutzer in 10 Minuten, Audit-Eintrag `queries.export`.
- Neue API-Route `GET /api/queries/export` (jede angemeldete Rolle, wie das Protokoll).
- Doku: Abschnitt Herunterladen im Protokoll-Guide.

## [0.57.0-rc26] - 2026-12-07 (Beta)

- JustPort: HTTPS ohne Zertifikatswarnung. Webseiten-Eintrag optional mit Zertifikat (vorhandenes, JustACME oder neu
  anfordern) und eigener Domain, die das Zertifikat abdeckt. Standard bleibt `.justdns` ohne Zertifikat.
- Eigene Domain wird intern auf die Node aufgelöst, nie an Upstreams, kein Rewrite nötig.
- HTTPS auf Port 443 der Block-Seite, Zertifikat je Name per SNI, erneuerte Zertifikate ohne Neustart.
- Schloss-Badge mit Zustand in der JustPort-Liste, passender JustACME-Eintrag wird wiederverwendet.
- Zertifikat/JustACME-Eintrag mit JustPort-Verknüpfung nicht löschbar, „verwendet von“ JustPort.
- `justport.json`: optional `publicName`, `certId` bzw. `acmeOrderId` je Eintrag, alte Dateien unverändert ladbar.
- HA: HTTPS-Teil in eigener Sammlung `justportCert`, ältere Nodes reichen sie durch.
- Fix: Namen unter `.justdns` gelten als lokal, der Zertifikatsdialog bietet dafür keine JustACME-Anforderung mehr an.
- Zertifikat muss die Domain abdecken, sonst wird Speichern abgelehnt. Doppelte Domain aus dem Cluster: Journal-Eintrag.
- Doku: JustPort-Guide de+en.

## [0.57.0-rc25] - 2026-12-07 (Beta)

- JustHome: Gruppen frei auf einem Raster mit 12 Spalten anordnen. Beim Ziehen erscheint das Raster, Gruppe rastet ein,
  andere rutschen nach unten, Lücken bleiben.
- Breite je Gruppe 3 bis 12 Spalten über die Ecke unten rechts, breite Gruppen zeigen mehrere Kacheln nebeneinander.
- Gruppen lassen sich jetzt auch in leere Bereiche und von unten nach oben ziehen, im Bearbeiten-Modus Platz unter der
  letzten Gruppe.
- Bestehende Portale werden beim ersten Öffnen automatisch in drei Spalten verteilt, Lücken neben hohen Gruppen werden
  aufgefüllt. Schmale Bildschirme und Suche: Gruppen
  fließen wie bisher.
- Portal-Daten: optionales Feld `layout` je Gruppe (Spalte, Zeile, Breite). Nichts zu tun beim Update, im Cluster erst alle
  Nodes aktualisieren, dann anordnen.
- Doku: Raster und Breite im JustHome-Guide.
- Eigene Freigaben (global, Gruppe, Gerät, Zeitplan) greifen jetzt gegen jede Sperrquelle: Phishing- und NRD-Sperre,
  CNAME-Uncloaking (geblocktes CNAME-Ziel einer freigegebenen Domain, etwa bei wechselnden CDNs) und Response-IP-Filter
  samt AAAA blockten freigegebene Domains bisher trotzdem, je nach Antwort nur ab und an. Gilt auch für Subdomains.
  Einträge aus Freigabe-Abos heben weiter nur Sperrlisten und Dienste auf.
- Freigaben als `@@||example.com^`, `@@||example.com^$important` oder URL (`https://www.example.com/seite`) werden
  verstanden: globale Liste, Geräte, Gruppen, Zeitpläne und Freigabe-Abos im AdGuard-Format. Bisher wurden solche
  Einträge an Geräten und Gruppen still ignoriert, global abgelehnt, Freigabe-Abos in `@@`-Syntax schlugen beim Abruf
  fehl. Solche Abos werden nach dem Update aktiv. Neue Einträge an Geräten, Gruppen und Zeitplänen werden als Host
  gespeichert.
- Gerät mit eigenen Regeln, aber ohne eigene Gruppe, in einem benannten Bereich behält die Freigaben des Bereichs,
  seiner Gruppe und deren aktiver Zeitpläne (bisher gingen sie verloren). Geräte mit eigener Gruppe erben nichts.
- Freigabe einer Zugriffsanfrage nur noch für einen echten Hostnamen.
- Docs: Listen und Richtlinien ergänzt (Freigabe gegen alle Sperrquellen, Schreibweisen, IPv6-Hinweis).

## [0.57.0-rc24] - 2026-12-06 (Beta)

- Web-UI schneller: Tabwechsel lädt nicht mehr die ganze App neu (Anmeldung, Einstellungen, Konto wurden bei jedem
  Klick neu geholt). Übersicht zeigt beim Zurückkehren sofort die letzten Zahlen, Uhr und Nodes laden im Hintergrund.
- Seiten laden erst beim ersten Öffnen, Start-Paket 1,5 MB auf 0,8 MB, UI-Dateien gzip-komprimiert (rund 250 kB statt 825 kB).
- Abfrage-Log: zwei Leseverbindungen, Uhr, Nodes und Zeitraum der Übersicht warten nicht mehr aufeinander.
  Privatsphäre-Auswertungen 60 Sekunden zwischengespeichert.

## [0.57.0-rc23] - 2026-12-06 (Beta)

- Zertifikate für DNS-Rewrites und JustZone-Einträge: beim Anlegen oder Bearbeiten ein vorhandenes Zertifikat
  wählen, keines (Standard) oder über JustACME ein neues anfordern, sofern ein DNS-Anbieter mit API-Token hinterlegt ist.
  - Passende Zertifikate stehen in der Auswahl oben, ein passender JustACME-Eintrag wird wiederverwendet statt
    doppelt bestellt.
  - Schloss in der Liste zeigt den Zustand: gültig, läuft in 30 Tagen ab, wird angefordert, fehlgeschlagen, fehlt
    oder deckt den Namen nicht ab.
  - Lokale Namen (.lan, .home.arpa, fritz.box und ähnliche) können keines anfordern, dafür stellt keine
    öffentliche CA aus.
  - Ein verknüpftes Zertifikat oder ein verknüpfter JustACME-Eintrag lässt sich nicht löschen, solange ein Rewrite
    oder Zonen-Eintrag darauf zeigt.
  - HA: Verknüpfungen gelten auf allen Nodes, ältere Nodes reichen sie unverändert weiter.
- Doku: Anleitungen zu Rewrites, JustZone, JustACME und Zertifikaten ergänzt.

## [0.57.0-rc22] - 2026-12-06 (Beta)

- Neuer Reiter Module rechts neben Einstellungen: Übersicht mit allen Modul-Schaltern (Admins), darunter die Seiten
  von JustHome, JustPort, JustZone, JustConnect und JustACME. Aus Geräte und Einstellungen entfernt. Alte Links auf
  Einstellungen > Module führen zum neuen Reiter.

## [0.57.0-rc21] - 2026-12-06 (Beta)

- JustACME: Schritt-für-Schritt-Anleitung direkt im Dashboard. Im Dialog DNS-Anbieter klappt „So richtest du … ein“
  die Schritte für Cloudflare, deSEC, Hetzner oder RFC 2136 (mit BIND-Beispiel) auf, unter Konto die für ZeroSSL.
- Doku: JustACME-Anleitung mit Schritt-für-Schritt-Abschnitt je Anbieter.

## [0.57.0-rc20] - 2026-12-06 (Beta)

- Neues Modul JustACME: echte Zertifikate von Let's Encrypt oder ZeroSSL per DNS-01, auch Wildcards. Aus, bis es
  unter Einstellungen > Module eingeschaltet wird.
  - DNS-Anbieter: Cloudflare, deSEC, Hetzner, RFC 2136 mit TSIG. Testen findet die Zone, ohne etwas zu ändern.
  - Auto-Erneuern pro Zertifikat ein- oder ausschaltbar, Standard an: neues Zertifikat 30 Tage vor Ablauf. Jetzt
    erneuern geht immer.
  - Schritte live in der Tabelle, Fehler mit Grund, neuer Versuch nach 1, 2, 4 Stunden bis einmal am Tag,
    Benachrichtigung beim ersten Fehlschlag.
  - Zertifikate landen im Zertifikatsspeicher, Art JustACME, wählbar für DoT, DoH, Blockseite und Dashboard.
    Schlüssel ECDSA P-256.
  - HA: nur der Hauptnode bestellt (ohne Hauptnode keiner), Anbieter, Konto und Schlüssel gehen verschlüsselt an alle Nodes.
  - Sicherung enthält Anbieter, Zertifikatsliste, Konto und Schlüssel.
- Dashboard über HTTPS: eigener Port 9443, Schalter und Zertifikat unter Zertifikate, nur für diese Node. Port 8080
  bleibt offen, Umleitung von HTTP auf HTTPS optional.
- Zertifikate: zeigt Dashboard und JustACME unter Genutzt von, ein von JustACME verwaltetes Zertifikat lässt sich
  dort nicht löschen.
- Dashboard über HTTPS: Umleitung nur über HTTPS einschaltbar, vorübergehend und ohne Cache; Sitzungs-Cookie
  Secure nach einer Anmeldung über HTTPS.
- Bei einem Update nichts zu tun, das Modul startet aus. Docker: für das Dashboard über HTTPS `9443:9443/tcp`
  veröffentlichen (neu in docker-compose.yml, bei `network_mode: host` nicht nötig).
- Doku: neue Anleitung JustACME, Zertifikate, Sicherung, Hochverfügbarkeit, Einstellungen und Docker ergänzt.

## [0.57.0-rc19] - 2026-12-06 (Beta)

- Eigene Upstream-Resolver: DoT nur mit Hostnamen, DoH mit URL samt eigenem Pfad, IP optional.
- Ohne IP: Bootstrap über Profil-Server bzw. `JUSTDNS_UPSTREAMS`, nie über den Server selbst; Prüfung alle 30 Minuten
  und bei jeder Änderung, bis zu zwei IPs je Hostname.
- Testen funktioniert auch ohne IP.
- JustHome: neuer Schalter „Erreichbarkeit prüfen“ je Seite (Hintergrund und Stil). Aus: keine Checks, keine
  Statuszeichen auf Kacheln und Gruppen. Schalter je Kachel bleiben erhalten.
- Doku: Einstellungen (eigene Resolver), JustHome.

## [0.57.0-rc18] - 2026-12-06 (Beta)

- JustConnect nutzt die volle Fensterbreite und -höhe, die Geräteliste ist breiter, hat größere Zeilen und scrollt
  nicht mehr seitlich. Lange Namen enden mit "…".
- JustConnect: Admins benennen Ordner über den Stift neben dem Ordnernamen um, leere Ordner lassen sich dort löschen.
- JustConnect: Der zweite Faktor wird einmal beim Öffnen von JustConnect abgefragt, nicht mehr vor jeder Sitzung.
  Nach einem gültigen Code öffnen sich beliebig viele Sitzungen bis zur Abmeldung, höchstens 12 Stunden. Die
  Einstellung heißt jetzt "Zweiter Faktor beim Öffnen von JustConnect".
- JustConnect: "Zurück zur Werkbank" heißt jetzt "Zurück zu den Verbindungen".
- JustConnect: Öffnet sich der WebSocket zu JustDNS nicht, sagt die Sitzung das und verweist auf den Reverse Proxy,
  statt nur "Verbindung abgebrochen". JustDNS schreibt ins Log, warum es eine Sitzung abgelehnt hat (kein
  WebSocket-Upgrade vom Proxy, Origin, abgelaufenes Ticket, fehlendes Recht, unlesbarer Zugang).
- Übersicht: Bei rekursiver Auflösung steht "Rekursiv (Root-Server)" in den Resolver-Antwortzeiten ganz oben.
  Upstreams darunter sind als Antworten der letzten 24 Stunden gekennzeichnet, von vor dem Umschalten oder vom
  Ausweichen.
- Nichts zu tun beim Update.
- Doku: JustConnect hinter einem Reverse Proxy, zweiter Faktor und Ordner; rekursive Auflösung in der Übersicht.

## [0.57.0-rc16] - 2026-12-06 (Beta)

- Protokoll: Rekursiv aufgelöste Anfragen tragen die Markierung "rekursiv". Details zeigen "Selbst aufgelöst ab
  den Root-Servern", Resolver-Filter und Übersicht "Rekursiv (Root-Server)".

## [0.57.0-rc15] - 2026-12-06 (Beta)

- Neues Modul JustConnect: SSH zu deinen Geräten direkt im Browser. Aus, bis es unter Einstellungen > Module
  eingeschaltet wird.
  - Keine eigenen Logins, nur die Benutzer aus JustDNS. Rechte pro Ordner und Benutzer: Verbinden, Zugangsdaten nutzen,
    Verwalten. Ein Gerät kann eigene Rechte bekommen, Bearbeiter können private Verbindungen anlegen.
  - Zugänge: Ed25519-Schlüssel erzeugen, Schlüssel importieren (OpenSSH oder PEM) oder Passwort. Verschlüsselt
    gespeichert, nach dem Speichern nie wieder angezeigt.
  - Host-Key wird beim ersten Verbinden bestätigt, ein geänderter Key blockt die Verbindung.
  - Neue Verbindung mit IP und Port, Vorschläge aus Geräteliste und JustPort. Port-Prüfung erst, wenn ein Port
    eingetragen ist. Erreichbarkeit jedes Geräts in der Liste, jede Minute neu geprüft.
  - Optional TOTP vor jeder Sitzung, standardmäßig aus.
  - Nur Adressen im lokalen Netz, höchstens 8 Sitzungen pro Benutzer und 32 insgesamt, keine Aufzeichnung.
    Audit-Log vermerkt Sitzungen und Änderungen. API-Tokens haben keinen Zugriff.
  - HA: Ordner, Verbindungen, Rechte, Host-Keys und Zugänge laufen über den verschlüsselten Sync auf jede Node.
- Sicherung enthält jetzt auch alle Benutzerkonten (Rolle, Passwort-Hash, Zwei-Faktor, API-Tokens) und JustConnect samt
  Schlüsseln und Passwörtern. Nach dem Einspielen gelten die Passwörter aus der Sicherung, das Konto, das einspielt,
  behält sein aktuelles Passwort, MFA und Admin-Rolle. Geänderte Konten melden sich neu an. Ältere Sicherungen ohne Konten lassen die vorhandenen Konten unangetastet.
- Audit-Log zeigt JustPort-Änderungen jetzt mit Text statt internem Namen.
- Nichts zu tun beim Update, das Modul startet aus.
- Doku: neue Anleitung JustConnect, Sicherung, Ersteinrichtung, Hochverfügbarkeit sowie Benutzer, Rollen und MFA ergänzt.

## [0.57.0-rc14] - 2026-12-06 (Beta)

- Neu: rekursive Auflösung. JustDNS fragt auf Wunsch die Root-Server und zuständigen Nameserver selbst, statt an
  Upstream-Resolver weiterzuleiten. Schalter unter Einstellungen > Upstream-Resolver > Selbst auflösen, standardmäßig aus.
  - Ausweichen auf die Upstreams bei Fehlern als eigener Schalter, standardmäßig aus (rein rekursiv).
  - IPv4-Roots immer, IPv6-Roots nur mit globaler IPv6-Route.
  - DNSSEC an: Signaturen werden selbst ab dem Root-Trust-Anchor geprüft.
  - Lokale Namen (`.local`, `.lan`, `home.arpa`, `fritz.box`, private Reverse-Zonen, Namen ohne Punkt) gehen nie an die
    Root-Server. NXDOMAIN, mit Ausweichen beantworten sie die Upstreams.
  - Höchstens 128 rekursive Auflösungen gleichzeitig, 16 je Domain. 0x20 an, kleiner Recursor-Cache mit TTL-Grenzen.
  - `localhost` antwortet mit `127.0.0.1` und `::1`, Namen ohne Punkt mit leerer Antwort.
  - JustZone und Conditional Forwarding greifen vorher, Filter und Rewrites bleiben unverändert.
  - CNAME-Ketten werden auch verfolgt, wenn das Ziel keinen Eintrag des gefragten Typs hat.
  - Query-Log zeigt `recursive` als Resolver. Eine Testabfrage alle 30 Sekunden prüft die Erreichbarkeit, Ausfall
    und Erholung unter System & Diagnose.
- Nichts zu tun beim Update, neue Einstellungen starten aus.
- Log-Stufe `normal`: gesprächige hickory-Module (Recursor, UDP, DNSSEC) loggen nur noch Fehler.
- Doku: neue Anleitung Rekursive Auflösung, Einstellungen und DNSSEC ergänzt.

## [0.57.0-rc13] - 2026-12-05 (Beta)

- Neues Modul JustZone: eigene Zonen im Heimnetz, etwa `home.example` oder `home.arpa`. Aus, bis es unter
  Einstellungen > Module eingeschaltet wird.
  - Wildcards: `*.home.example` trifft jede Subdomain, `*.apps` alles unter `apps`. Exakter Eintrag vor Wildcard,
    längere Wildcard vor kürzerer, längste Zone gewinnt.
  - Einträge mit IPs und Adressobjekten (A/AAAA) oder als CNAME, TTL je Eintrag, Standard-TTL je Zone (60 s).
  - Unbekannte Namen je Zone weiterreichen oder NXDOMAIN. Fehlender Typ = leere Antwort.
  - CNAME-Ziele in Zonen oder Rewrites lokal aufgelöst, sonst über Upstream + Conditional Forwarding, ohne
    Sperrlisten und Response-IP-Filter (Marke "ungefiltert").
  - Zone selbst und Namen zwischen Zone und Eintrag antworten NODATA statt NXDOMAIN.
  - Reihenfolge: Rewrite, JustHome/JustPort, JustZone, Conditional Forwarding, Filter, Upstream.
  - Seite unter Geräte mit Zonen als Akkordeon, Feld "Name testen", Hinweis bei Rewrite vor Eintrag.
- Entscheidungsweg im Protokoll nennt den JustZone-Eintrag.
- Adressobjekte: Umbenennen zieht in Zonen mit, Löschen wird abgelehnt, solange eine Zone es nutzt.
- Zonen in eigener Datei `zones.json` (`JUSTDNS_ZONES_PATH`), im Cluster je Zone abgeglichen, Teil des Backups.
  Nichts zu tun beim Update.
- API `/api/justzone*`, Schreiben nur Admin, Änderungen im Audit-Log.
- Doku: neue Anleitung JustZone.
- Einstellungen → Cache: neue Einstellung „TTL geblockter Antworten“, Vorgabe 10 Sekunden, 0 bis 3600.
- NXDOMAIN und leere Block-Antworten (NODATA) tragen jetzt einen SOA mit dieser TTL als Minimum, Geräte cachen sie
  nicht mehr nach eigener Vorgabe.
- Doku: Abschnitt Cache in den Einstellungen.

## [0.57.0-rc12] - 2026-12-05 (Beta)

- Suche (Alles entdecken, Strg/Cmd+K): JustHome und JustPort sind jetzt auffindbar, mit Link zur Anleitung.
- Neues Konto-Menü rechts oben: Badge mit Anfangsbuchstabe, Benutzername + Rolle, Pfeil. Menü mit Name, Rolle +
  Rechten, Mein Konto, Passwort und Zwei-Faktor (Etikett Aktiv oder Einrichten), API-Tokens mit Anzahl, Sprache
  DE/EN, Abmelden.
- Ring um den Badge zeigt den Zwei-Faktor-Stand: durchgehend grün = aktiv, gestrichelt bernstein + Punkt = nicht
  eingerichtet.
- Menü-Einträge springen direkt zum passenden Abschnitt der Konto-Seite.
- API: `GET /api/account` liefert jetzt auch `tokenCount`.
- Doku: Konto-Menü im Benutzer-Guide.

## [0.57.0-rc11] - 2026-12-05 (Beta)

- Updater räumt jetzt auch alte Updater-Images und Images ohne Tag weg, nach jedem Update und bei jedem Start.
  Laufendes Image + direkter Vorgänger bleiben, je für JustDNS und Updater.

## [0.57.0-rc10] - 2026-12-05 (Beta)

- Neues Modul JustPort: kurze Namen für Dienste im Heimnetz, etwa `kino.justdns` statt `192.168.20.40:8096`. Aus,
  bis es unter Einstellungen > Module eingeschaltet wird.
  - Webseite: Name zeigt auf die Node, Port 80 antwortet mit `302` auf Ziel + Pfad + Query. HTTPS für JustPort-Namen
    wird vor dem Zertifikat abgebrochen, der Browser fällt auf HTTP zurück.
  - Minecraft Java: Name zeigt auf die Ziel-IP, SRV-Record `_minecraft._tcp` liefert den Port.
  - Sonstiges: Name zeigt auf die IP, der Port bleibt nötig.
  - Seite mit Liste, Weg in drei Schritten und Prüfung (Name, Erreichbarkeit, Cluster).
- DNS: lokale Antworten können jetzt SRV-Records liefern (bisher nur A/AAAA).
- Port-80-Listener läuft auch bei ausgeschalteter Block-Seite, sobald JustPort Webseiten-Namen hat.
- Einträge in eigener Datei `justport.json` (`JUSTDNS_JUSTPORT_PATH`), im Cluster einzeln abgeglichen, Teil des Backups.
  Nichts zu tun beim Update.
- JustHome-Portale und JustPort-Namen können sich nicht mehr gegenseitig überschreiben.
- Doku: neue Anleitung JustPort.

## [0.57.0-rc9] - 2026-12-05 (Beta)

- Sicherheit: zip-Bibliothek 7.4 auf 9.9, schließt die bekannten zip-Sicherheitsmeldungen. JustDNS schreibt nur
  zip-Dateien (Support-Bundle), entpackt werden keine fremden Archive; das Bundle bleibt gleich.

## [0.57.0-rc8] - 2026-12-05 (Beta)

- Health: JustDNS fragt alle 10 Sekunden den eigenen DNS-Listener per UDP und TCP. Keine Antwort (3 Fehlversuche
  in Folge, direkt nach dem Start 2) lässt `/api/health` mit `dns` fehlschlagen, der Container wird ungesund und
  ein Update ohne funktionierendes DNS wird zurückgerollt. Bisher zählte nur die Webseite.
- Health: neues Feld `upstream` (`ok`, `fail`, `unknown`) in `/api/health`, ob die DNS-Upstreams antworten. Nur
  Hinweis, macht Health nie rot.
- Updater: Rollback, wenn die vorherige Version ihre Upstreams erreichte und die neue binnen 90 Sekunden
  (`JUSTDNS_UPDATE_UPSTREAM_TIMEOUT`) dreimal `fail` und nie `ok` meldet. Aktiv ab dem Update nach diesem.
- Doku: Updates- und Systemlog-Anleitung beschreiben Selbsttest und Upstream-Vergleich.

## [0.57.0-rc7] - 2026-12-05 (Beta)

- Upstreams: ein Port in `JUSTDNS_UPSTREAMS` (`ip:port`) bleibt erhalten. Bisher ging die Abfrage immer an Port 53
  und schlug fehl, wenn der Resolver woanders lauscht.

## [0.57.0-rc6] - 2026-12-05 (Beta)

- Version: JustDNS liest seine Version aus einer Datei im Image. Manche NAS-Oberflächen (UGREEN, Synology) speichern
  `APP_VERSION` des Images fest im Container, nach einem Update zeigte das Dashboard dann die alte Version und ein
  Cluster-Update wartete auf diese Node bis zur Zeitüberschreitung. Behebt sich beim nächsten Update von selbst.
- Updater: `APP_VERSION` und `JUSTDNS_UPDATER_VERSION` werden nie in den neuen Container übernommen; die
  Versionsprüfung vor einem Update liest das Image, nicht den Container. Auch der Updater liest seine eigene Version
  aus einer Datei.

## [0.57.0-rc2] - 2026-12-05 (Beta)

- Updates: Hinweis „Updater einmal erneuern" unter System & Diagnose, nur wenn der Updater von Hand erneuert werden
  muss: ein Updater von vor v0.56.0 (kann sich nicht selbst aktualisieren) oder gar keiner (nicht unter Unraid). Ein Befehl zum Kopieren; er findet
  Ordner und Compose-Projekt selbst und braucht kein Compose-Plugin auf dem Host. Der Hinweis verschwindet, sobald der
  neue Updater läuft.
- Cluster-Update: die Hauptnode listet jede Node, deren Updater erneuert werden muss, mit Adresse und Befehl (das
  melden Nodes ab dieser Version).
- Nodes melden im Cluster, ob ihr Updater sich selbst aktuell hält.
- Doku: Update- und HA-Leitfaden verweisen auf den Hinweis statt auf lange Schritte von Hand.

## [0.57.0-rc1] - 2026-12-05 (Beta)

- Speicher: JustDNS braucht deutlich weniger RAM, ohne Funktion zu verlieren und ohne langsamere Antworten.
  - Blocklisten: alle Block-Feeds teilen sich eine kompakte Tabelle, eine Domain auf mehreren Feeds liegt nur
    einmal im Speicher. Sperren nennen weiterhin den genauen Feed. Jede Abfrage prüft alle Feeds in einem
    Durchgang statt einem Durchgang je Feed.
  - Protokoll-Datenbank: Speicher-Budget jetzt ein Viertel des RAM (128 bis 1024 MB) statt bis zu 60 % des
    Container-Limits, höchstens 2 Threads. Der Cache wird alle 5 Minuten geleert, wenn keine Abfrage läuft
    und er 32 MB oder mehr belegt, die Datenbank behält nach einem Report also nicht mehr ihr volles Budget.
  - Linux: höchstens 2 malloc-Arenen, freier Speicher geht alle 5 Minuten an das System zurück, damit der RAM
    nach einem Report oder Listen-Refresh nicht oben bleibt.
  - Statistik je Gerät: höchstens 10.000 Domain-Einträge pro Stunde insgesamt, die aktivsten Geräte zuerst.
- Doku: Listen-, Geräte-, Raspberry-Pi- und Docker-Anleitung beschreiben das neue Speicher-Budget.

## [0.56.0] - 2026-12-05

Alles aus den Betas 0.56.0-rc1 bis 0.56.0-rc23 in einer stabilen Version.

- Neu: komplett neues Dashboard **Horizont**. Helles und dunkles Design, Navigationsleiste mit sechs Bereichen,
  Unterseiten als Tabs, „Alle Bereiche" mit `Strg K`, schwebende Tab-Leiste am Handy. Schriften mitgeliefert, keine
  Google Fonts mehr.
- Übersicht: **Tagesuhr** der letzten 24 Stunden (pro Stunde oder Viertelstunde, innen geblockt, außen
  durchgelassen), Zeitraum per Hover, Klick und Ziehen. Im Cluster alle Nodes oder eine einzelne.
- Abfrageprotokoll: jede Zeile erklärt ihre Entscheidung, „Nur für dieses Gerät erlauben" bei geblockten Anfragen.
  Geräte zeigen „x % geblockt", Listen „x Treffer heute".
- Hochverfügbarkeit: Tabs Nodes, Verlauf & Diagnose, Werkzeuge, Cluster-Update. Diagnose-Urteil, Sync-Verlauf,
  Konfigurationsvergleich, Last pro Node, Verbindungstest und Failover-Übung. Alarm bei länger fehlendem Sync. Eine
  entfernte Node kann wieder beitreten, klare Hinweise bei gescheitertem Beitritt.
- Updates: Vollbildansicht mit Fortschritt, auch beim Cluster-Update; das Dashboard lädt sich danach selbst auf die
  neue Version. Eine Version wird erst angeboten, wenn ihr Image-Build grün durch ist.
- Updater: das Update klont den laufenden Container über die Docker API. Läuft mit jedem Compose-Projekt,
  `docker run`, Portainer, Unraid und Synology; bei macvlan und ipvlan bleiben IP- und MAC-Adresse. Der alte
  Container bleibt, bis der neue gesund ist, mit Rollback und Fortsetzen nach einem Neustart. Prüfung vor jedem
  Update, kein Downgrade.
- Updater: **hält sich selbst aktuell**. Vor einem Update zieht er auf die Zielversion, im Leerlauf auf den
  laufenden JustDNS-Stand nach (auch nach einem Update von Hand, mit Portainer oder Watchtower). In `.env` wird
  nichts festgeschrieben. Updater von vor dieser Version brauchen einmal ein Erneuern von Hand, siehe
  Update-Leitfaden.
- Cluster-Update: zuerst wird jede Node geprüft, ein Problem stoppt den Lauf, bevor eine Node angefasst wird;
  Fehler und Rollbacks werden sofort mit Grund gezeigt.
- Update-Prüfung: GitHub-Limit für Anfragen wird erkannt, letztes Ergebnis bleibt, Tags kommen dann aus der
  Registry. Optional `JUSTDNS_GITHUB_TOKEN`.
- Diagnose: Support-Bundle mit allen Cluster-Nodes (anonymisiert), aktuelle Probleme, Ereignis-Journal und Zeitleiste
  pro Funktion, Fehler nachstellen mit Debug-Log auf Zeit, Start- und Absturzberichte, stündliche Logdateien
  (24 Stunden).
- Seitenanalyse: ein Gerät bis zu zwei Minuten aufzeichnen und sehen, was eine Seite lädt und was geblockt wurde.
- API-Tokens für Skripte und Home Assistant, `GET /api/integration`, Feld `event` im Webhook, Token darf das
  Cluster-Update starten. Neue Anleitung Home Assistant.
- Audit-Log erfasst viele weitere Änderungen; Discord-Einladung im Dashboard.
- Wartung: Node 24, Debian 13.8, Docker CLI 29.10 im Updater (braucht Docker 19.03 oder neuer auf dem Host),
  Bibliotheken aktualisiert.
- Doku: keine festen Updater-Versionen mehr. Das Updater-Image bekommt ein wanderndes Tag `:beta`; Beta-Installationen
  nutzen `JUSTDNS_UPDATER_TAG=beta`, stabile `latest`. Raspberry-Pi-Anleitung und README sagen nicht mehr „nur Beta".

## [0.56.0-rc23] - 2026-12-05 (Beta)

- Updater: aktualisiert sich zuerst selbst. Vor einem Update auf eine neue Version startet der Updater sein
  eigenes Image dieser Version, das übernimmt und das Update mit der neuesten Logik ausführt. Klappt das nicht,
  macht der bisherige Updater das Update wie bisher.
- Updater: zieht im Leerlauf nach. Etwa alle zehn Minuten vergleicht er seine Version mit dem laufenden
  JustDNS-Container und zieht auf dieselbe Version nach, auch nach einem Update von Hand, mit Portainer oder
  Watchtower.
- Updater: schreibt `JUSTDNS_UPDATER_TAG` nicht mehr in `.env`; setzt ein späteres `docker compose up` ihn auf
  `:latest` zurück, zieht er von selbst wieder nach. Neue Einstellung `JUSTDNS_UPDATER_SYNC_SECS` (standardmäßig
  600).
- Updater: Image kennt seine Version (`JUSTDNS_UPDATER_VERSION`); nie zurück auf einen älteren Updater und nie
  unter den laufenden JustDNS-Stand. Ein neuer Updater, der den alten nicht entfernen kann, wartet statt parallel
  zu laufen.
- Doku: `docker.md` listet die Updater-Einstellungen, Vorgabe für den Health-Timeout auf 180 s korrigiert.
- Doku: Update-Leitfaden erklärt den selbstpflegenden Updater und das einmalige Erneuern für Updater vor rc22,
  mit Version für Beta-Installationen und einem Weg ohne `docker compose` auf dem Host.

## [0.56.0-rc22] - 2026-12-05 (Beta)

- Updater: das Update klont den laufenden Container über die Docker API statt `docker compose up`. Läuft mit
  beliebigem Compose-Projektnamen, relativen Pfaden, `docker run`, Portainer, Unraid und Synology. Labels,
  Bind-Mounts und anonyme Volumes bleiben erhalten.
- Updater: bei macvlan und ipvlan behält der Container nach dem Update IP- und MAC-Adresse, auch ohne feste
  `ipv4_address`. Behebt die Follower-Node auf macvlan, die beim Cluster-Update nicht zurückkam.
- Updater: der alte Container bleibt (gestoppt, umbenannt), bis der neue gesund ist; ein Rollback holt ihn mit
  derselben Adresse zurück. Ein durch Neustart unterbrochenes Update wird fertig oder rollt sich selbst zurück.
- Updater: prüft vor jedem Update (Docker API, Container, Image, Plattenplatz) und hält mit dem Grund an, ohne
  die laufende Version anzufassen.
- Updater: aktualisiert sich nach einem erfolgreichen Update selbst auf dieselbe Version. Ein Updater von vor
  dieser Version braucht einmal ein manuelles Erneuern (`docker compose pull updater && docker compose up -d
  updater`).
- Cluster-Update: die Hauptnode lässt zuerst jede Node prüfen; ein Problem auf einer Node stoppt den Lauf, bevor
  eine Node aktualisiert wird, und steht in der Zeile dieser Node.
- Updater: geht nie auf eine ältere Version zurück (`JUSTDNS_UPDATE_ALLOW_DOWNGRADE=1` erlaubt es); Heartbeat läuft
  auch während Pull und Gesundheitsprüfung; Dateien in `/data/update` werden geschrieben, ohne Symlinks zu folgen.
- Update-Prüfung: GitHub-Limit für Anfragen (403/429) wird erkannt: kein Fehler, letztes Ergebnis bleibt, Karte
  zeigt die Zeit des nächsten Versuchs, bis zum Reset keine GitHub-API-Aufrufe (auch nicht über "Erneut prüfen"
  oder Kanalwechsel). Tags kommen dann aus der ghcr-Registry, angeboten werden nur Builds, die sicher erfolgreich
  waren. Optional `JUSTDNS_GITHUB_TOKEN` (5000/h) und ETag-Wiederverwendung.
- Doku: Update-Leitfaden zu Installationen ohne offizielle Compose-Datei und den neuen Update-Schritten;
  HA-Leitfaden zur Prüfung vor dem Cluster-Update.

## [0.56.0-rc21] - 2026-12-05 (Beta)

- Support-Bundle: im Cluster kommen immer alle Nodes in das eine Bundle, ohne Auswahl. Protokoll, Journal,
  Updater-Log und Updater-Status jeder Node kommen über den versiegelten Cluster-Weg, jede Node liegt in einem eigenen Ordner unter
  `nodes/`, die Hauptnode zuerst.
- Support-Bundle: `node.json` je Node mit Node-ID, Name und Adresse (anonymisiert als Platzhalter wie `host-1`
  und `node-1`), Rolle, Version und Erreichbarkeit. Eine nicht erreichbare Node steht mit Grund im Bundle, das Bundle wird
  trotzdem erstellt.
- Support-Bundle: das Feld "Anfragen eines Geräts" und die Checkbox "Andere Nodes mitnehmen" sind weg, ebenso
  die Parameter `device` und `cluster` von `GET /api/support/bundle`.
- Doku: System & Diagnose beschreibt das Bundle mit allen Nodes.

## [0.56.0-rc20] - 2026-12-05 (Beta)

- Home Assistant: `GET /api/integration` liefert jetzt die letzten 24 Stunden des ganzen Clusters, dieselben
  Zahlen wie die Übersicht, auf jeder Node. Vorher meldete jede Node nur ihre eigenen Anfragen.
- API-Tokens: ein Administrator-Token darf das Cluster-Update starten (`POST /api/ha/cluster-update`), damit Home
  Assistant alle Nodes der Reihe nach aktualisieren kann. `/api/integration` zeigt ein laufendes Cluster-Update.
- Doku: neue Anleitung "Home Assistant" (Token, Installation über HACS oder Marketplace, Einrichtung, Cluster).
  Der Audit-Log-Text sagt jetzt, bei welchen Token-Änderungen der Name des Tokens steht.

## [0.56.0-rc19] - 2026-12-05 (Beta)

- Cluster-Update: meldet der Updater einer Node einen Fehlschlag oder Rollback, hält das Update sofort an und
  zeigt den Grund, statt 15 Minuten bei "startet neu" zu stehen. Die Zeile der Node zeigt, wie lange die
  Hauptnode noch wartet.
- Cluster-Update: ist eine Node aktualisiert, aber unter ihrer Cluster-Adresse nicht mehr erreichbar (macvlan
  ohne feste IP), läuft das Update weiter und zeigt die neue Adresse als Hinweis.
- Cluster-Update: nach 15 Minuten ohne Rückmeldung nennt der Abbruch das Updater-Log und die feste
  `ipv4_address` bei macvlan.
- Doku: der HA-Leitfaden beschreibt den Reiter Cluster-Update und die Abbruchgründe.

## [0.56.0-rc18] - 2026-12-05 (Beta)

- API-Tokens: unter Konto lassen sich Tokens für Skripte und Integrationen wie Home Assistant erstellen
  (Bestätigung mit Passwort, bei Zwei-Faktor mit Code). Ein Token hat höchstens die gewählte Rolle und nie mehr
  als das Konto, wird nur einmal angezeigt und lässt sich jederzeit widerrufen. Konten, Benutzer, HA und Backups
  lassen sich damit nicht verwalten. Admins sehen und widerrufen Tokens unter Benutzer.
- Neu: `GET /api/integration` liefert alles für ein Dashboard in einem Aufruf (Version, Hauptnode, Pause, Zahlen
  der letzten 24 Stunden, Probleme, für Admins Update-Stand und Nodes).
- Benachrichtigungen: das generische Webhook-Format enthält zusätzlich das Feld `event` (zum Beispiel `node_down`,
  `update`, `phishing`), damit Automationen ohne Textauswertung reagieren können.
- Audit-Log: erstellte und widerrufene Tokens, gesperrte Adressen nach falschen Tokens, Änderungen über einen Token
  mit dessen Namen.

## [0.56.0-rc17] - 2026-12-05 (Beta)

- Tagesuhr: die Uhr zeigt die letzten 24 Stunden, nach dem Zeiger beginnt gestern. Diese Strahlen sind jetzt
  blasser, und die Beschriftung lautet zum Beispiel "gestern 15:00 bis 16:00". Vorher sah der Vortag wie die
  Zukunft aus.
- Doku: die Übersicht beschreibt das aktuelle Dashboard und die Tagesuhr.

## [0.56.0-rc16] - 2026-12-05 (Beta)

- Hochverfügbarkeit: der Prüfpunkt "Ausfallschutz" heißt jetzt "Geräte je Node" und ist nur ein Hinweis (grauer
  Punkt) statt einer Warnung. Geräte fragen meist die erste eingetragene DNS-Adresse und wechseln erst bei einem
  Ausfall, dass viele nur eine Node fragen, ist also normal. Ob der Wechsel klappt, zeigt Werkzeuge > Ausfall
  proben.
- Doku: der HA-Leitfaden beschreibt jetzt Verlauf & Diagnose und die Werkzeuge.

## [0.56.0-rc15] - 2026-12-05 (Beta)

- Update: eine neue Version wird erst angeboten, wenn ihr Image-Build auf GitHub komplett und erfolgreich
  fertig ist (Updater, Upgrade-Test, Docker Hub). Läuft er noch oder ist er fehlgeschlagen, bleibt die vorige
  Version das Angebot.

## [0.56.0-rc14] - 2026-12-05 (Beta)

- Support-Karte: die Zähler "Bereiche (24 h)" sind weg, normale Ereignisse sahen wie Probleme aus. Die
  Zeitleiste ist zugeklappt und öffnet sich über "Zeitleiste anzeigen", der Bereich wird per Auswahl gewählt.

## [0.56.0-rc13] - 2026-12-05 (Beta)

- Zeitleiste je Funktion (System & Diagnose): alle Ereignisse der letzten 24 Stunden, Filter je Bereich und
  "Nur Probleme", jede Zeile und die ganze Liste kopierbar.
- Fehler nachstellen: schaltet das Protokoll für 2 bis 30 Minuten auf Debug, mit Countdown. Die Stufe geht von
  selbst zurück, auch bei geschlossenem Browser. Nur für Admins, im Audit-Log vermerkt.
- Support-Bundle: optional die Anfragen eines Geräts der letzten Stunde (Domains bleiben lesbar, Rückwärts-Lookups
  werden beim Anonymisieren ersetzt) und optional die Teile der anderen Cluster-Nodes. Ältere Nodes erscheinen
  als "nicht verfügbar". Fehler aus der Oberfläche liegen als `ui-errors.json` bei.
- Fehler aus der Oberfläche: Abstürze einer Seite, Skriptfehler und Serverfehler (HTTP 500) landen im Journal.
  Stürzt eine Seite ab, bleibt die Navigation nutzbar.
- Journal um Benachrichtigungen, Anmeldung, Einstellungen, Geräte, Zeitpläne, Berichte, Anfragen-Log, Analyse,
  Metrics und Oberfläche erweitert. Ein falsches Metrics-Token wird vermerkt.
- Audit-Log: Änderungen an Listen, Umschreibungen, Aliasen, Geräten, Gruppen und Zeitplänen werden jetzt
  vermerkt, ebenso fehlgeschlagene Zertifikats-, Backup- und Update-Aktionen, Backup-Export und gesperrte
  JustHome-Anmeldungen. Wird das Log voll, fallen zuerst Konfigurationseinträge weg, Anmeldeereignisse bleiben
  länger.

## [0.56.0-rc12] - 2026-12-05 (Beta)

- Support-Bundle (System & Diagnose): ein Knopf packt die letzten 1, 6, 12 oder 24 Stunden aller Funktionen in
  eine ZIP-Datei, die sofort heruntergeladen wird. Passwörter, Schlüssel, Tokens und die Webhook-Adresse werden
  entfernt, Geräte-IPs, MAC-Adressen, Gerätenamen, Benutzernamen und Host-Name durch Platzhalter
  ersetzt (abschaltbar). Nur für Admins,
  im Audit-Log vermerkt.
- Aktuelle Probleme (System & Diagnose): offene Probleme der letzten 24 Stunden je Funktion, zum Beispiel ein
  belegter Port, ein Upstream ohne Antwort, ein nicht erreichbarer JustHome-Eintrag oder eine fehlgeschlagene
  Liste. Jede Zeile lässt sich kopieren.
- Ereignis-Journal je Funktion (DNS, TLS, Upstreams, Block-Seite, JustHome, Listen, Regeln, Updater, Cluster,
  Backup, System): Zustandswechsel und Fehler mit Zeit und Dauer, bleibt über Neustarts erhalten.
- Diagnose-Logdatei: stündliche Dateien, 24 Stunden aufbewahrt, höchstens 100 MB gesamt, ältere Dateien werden
  gelöscht. Mehr Details in der Datei (debug für JustDNS), die Konsole bleibt auf der gewählten Stufe.
  `JUSTDNS_SYSLOG_RETENTION` zählt jetzt Stunden (Standard 24). Alte Tagesdateien werden automatisch entfernt.
- Startbericht bei jedem Start (Version, Netzwerk, Listener, freier Platz) mit den Änderungen seit dem letzten Start.
- Absturzbericht bei einem Panic und Hinweis nach einem unsauberen Ende (zum Beispiel Speicher voll oder
  Host-Neustart).
- Updater: schreibt ein eigenes Log nach `/data/update/updater.log` (1 MB, eine ältere Kopie). Greift nach dem
  Ziehen des neuen Updater-Images (`justdns-updater`) und Neuerstellen des Sidecars.

## [0.56.0-rc11] - 2026-12-04 (Beta)

- Übersicht: der Sync-Status zählt nur aktuelle Cluster-Mitglieder. Eine Node, die den Cluster verlassen hat oder
  entfernt wurde, erscheint nicht mehr als „1 von 2 Nodes synchron“, solange ihre Anfragen noch im 24-Stunden-Fenster
  liegen.

## [0.56.0-rc10] - 2026-12-04 (Beta)

- Cluster: eine Node, die den Cluster verlassen hat oder entfernt wurde, lässt sich wieder von der anderen Seite
  aufnehmen. Hochverfügbarkeit dort erneut einschalten oder den Cluster-Schlüssel speichern öffnet ihre Cluster-API
  wieder (vorher half nur ein Beitritt, der auf dieser Node selbst gestartet wurde, alles andere endete mit HTTP 404).
  Wird im Audit-Log festgehalten.
- Audit-Log: Hochverfügbarkeit ein- und ausschalten mit lesbaren Namen.

## [0.56.0-rc9] - 2026-12-04 (Beta)

- Cluster-Beitritt: klarer Hinweis bei HTTP 404 statt des rohen Fehlers. Nennt die Ursachen: Hochverfügbarkeit aus
  oder kein Cluster-Schlüssel auf der anderen Node, die Node wurde aus dem Cluster entfernt (dann den Beitritt auf
  dieser Node starten), oder die Adresse trifft JustDNS nicht (bei macvlan die Container-IP, nicht die Host-IP).
- Audit-Log: Cluster-Beitritt mit Adresse und Ergebnis, fehlgeschlagene Beitritte mit Grund. Neuer Eintrag, wenn
  sich eine andere Node mit dieser verbindet. Alle Aktionen zu Hochverfügbarkeit und Seitenanalyse mit lesbaren
  Namen.

## [0.56.0-rc8] - 2026-12-04 (Beta)

- Seitenanalyse (System & Diagnose): ein Gerät bis zu zwei Minuten aufnehmen und sehen, was eine Seite alles
  nachlädt, nach Firmen gruppiert auf einer Zeitachse mit drei Wellen, samt dem, was geblockt wurde. Hinweis auf
  geblockte Domains, die vermutlich zur Seite gehören, Freigabe für das Gerät oder für alle direkt dort.
  Hintergrund-Anfragen ausgeblendet. Nur im Speicher, nichts gespeichert, läuft auf der Node, deren Oberfläche offen
  ist.
- Updater: kein Port-80/443-Override bei macvlan, ipvlan oder host-Netz, ein früher angelegtes Override wird dort
  entfernt. Behebt hängende oder fehlschlagende Updates mit macvlan, etwa auf NAS-Systemen.
- Updater: startet der neue Container wegen der Blockseiten-Ports nicht (etwa Port 80 am Host belegt), läuft das
  Update ohne sie erneut und sie werden nicht wieder angelegt. Rollback stellt den exakten vorherigen Stand her.
- Updater: ein eigenes `docker-compose.override.yml` wird nicht mehr ersetzt.
- Update: Hinweis, wenn sich die macvlan-Adresse beim Update geändert hat, mit dem Tipp, eine feste `ipv4_address`
  zu setzen.
- Community: neuer Discord-Einladungslink in Oberfläche und README.
- Greift nach dem Ziehen des neuen Updater-Images (`justdns-updater`) und Neuerstellen des Sidecars.

## [0.56.0-rc7] - 2026-12-04 (Beta)

- Community: Discord-Einladung in der Fußzeile jeder Dashboard-Seite und auf Anmelde- und Einrichtungsseite.
- README: Discord-Badge und Abschnitt Community.

## [0.56.0-rc6] - 2026-12-04 (Beta)

- Hochverfügbarkeit: Seite in Tabs Nodes, Verlauf & Diagnose, Werkzeuge, Cluster-Update. Glas-Look wie das übrige UI.
- Diagnose: Urteil mit Prüfpunkten aus vorhandenen Daten (Nodes erreichbar, Abgleich pünktlich, gleiche Version,
  Uhrzeit, Konfiguration gleich, Updater, Ausfallschutz). Hinweis bei ungleichen Versionen im Cluster.
- Node-Karten: Laufzeit und Updater-Status je Node.
- Verlauf des Abgleichs je Node im 15-Minuten-Raster (7 Tage) plus Ereignis-Log (Abgleich fehlgeschlagen/wieder
  da, Versionswechsel, Uhr-Abweichung, Node hinzugefügt/entfernt, Ausfallprobe). Gespeichert in `ha-history.json`
  im Datenordner.
- Verbindungstabelle: Dauer des Abgleichs, Uhr-Abweichung, Laufzeit, Updater je Node.
- Konfigurationsvergleich: Prüfsumme und Anzahl Einträge je Bereich (Einstellungen, Listen, Regeln, Geräte,
  Zeitpläne, Benutzer, Zertifikate).
- Ausfallschutz: welche Geräte welche Node fragen, Geräte mit nur einer Node zuerst.
- Werkzeuge: "Verbindung testen" (Adresse, DNS, Port, JustDNS, Schlüssel, Uhrzeit) mit dem Schritt, der hakt.
- Werkzeuge: "Ausfall proben" nimmt eine Node 15 bis 300 Sekunden aus dem DNS und zeigt danach, welche Geräte
  ausgewichen sind. Nur wenn eine andere Node gesund ist, nur eine Probe gleichzeitig im Cluster, nicht auf Nodes
  mit älterer Version. Nicht gespeichert, ein Neustart beendet die Probe. Von beiden Seiten abbrechbar.
- Werkzeuge: Diagnose-Paket aller Nodes als eine Datei (Status, Verlauf, Ereignisse, Logs; ohne Passwörter und
  Schlüssel).
- Benachrichtigungen: neue Meldung, wenn der Abgleich mit einer Node länger ausfällt (Standard 15 Minuten), und
  wenn er wieder läuft.

## [0.56.0-rc5] - 2026-12-04 (Beta)

- Wartung: Image-Build auf Node 24 (Node 20 hat keinen Support mehr), Debian 13.8, aktuelle GitHub Actions.
- Updater-Sidecar auf Docker CLI 29.10. Braucht Docker 19.03 oder neuer auf dem Host; auf einem älteren Host bleibt
  der Updater aus und das Dashboard zeigt das Update von Hand.
- Bibliotheken aktualisiert (rustls, hyper, http, sha2, qrcode und weitere, Pakete der Web-Oberfläche). DuckDB und die
  DNS-Bibliothek hickory bleiben vorerst auf ihrer Version.
- Build-Werkzeuge der Web-Oberfläche: alle bekannten Sicherheitswarnungen behoben.

## [0.56.0-rc4] - 2026-12-04 (Beta)

- Cluster-Update: bevor eine Node angefasst wird, werden alle Nodes geprüft. Ist eine Node nicht erreichbar, hat sie
  keinen Updater (zum Beispiel Unraid- oder `docker run`-Installation) oder einen zu alten für Beta-Versionen, startet
  das Update nicht und die Node zeigt, was zu tun ist. Mehrere solche Nodes werden alle auf einmal gezeigt.
- Cluster-Update: statt nur "http status 409" erscheint der eigentliche Grund der Node.
- Compose: die `docker-compose.yml` im Wurzelverzeichnis entspricht jetzt `deploy/docker-compose.yml` und bringt den
  Updater-Sidecar mit. Wer die alte Datei im Wurzelverzeichnis genutzt hat: sie hatte andere Volume-Namen
  (`<ordner>_justdns-data`), die Daten vorher nach `justdns-data` und `justdns-keys` kopieren.
- Texte: der Hinweis zu einem alten Updater sagt jetzt, den Sidecar neu zu erstellen (Neustarten reicht nicht).

## [0.56.0-rc3] - 2026-12-04 (Beta)

- Updates: neue Vollbild-Ansicht während ein Update läuft. Ring mit den fünf Schritten (Sicherung, Laden, Neustart,
  Prüfen, Neu laden), Schrittzähler, Zeit je Schritt, Gesamtzeit und übliche Dauer des aktuellen Schritts. Am Ende ein
  kurzer Countdown, dann lädt das Dashboard die neue Version.
- Updates: "Im Hintergrund weiterlaufen lassen" macht aus der Ansicht eine kleine Pille mit Fortschritt, Klick öffnet
  sie wieder. Nach Seitenwechsel oder Neuladen nimmt die Ansicht ein laufendes Update wieder auf.
- Cluster-Update: dieselbe Ansicht mit einem Ring-Abschnitt je Node, Liste aller Nodes mit Zustand, Hauptnode zuletzt.
  Lädt erst neu, wenn der Hauptnode mit der neuen Version antwortet.
- Updates: ein alter Updater-Status von einem früheren Update wird ignoriert, ein Rollback zeigt eine klare Meldung.

## [0.56.0-rc2] - 2026-12-04 (Beta)

- Query-Log: im Detail einer geblockten Anfrage neu "Nur für dieses Gerät freigeben". Trägt die Domain in die eigene
  Regel des Geräts ein, andere Geräte bleiben geblockt. Eine Adresse ohne Gerät bekommt eines.
- Geräte: jedes Gerät zeigt "x % geblockt" der letzten 24 Stunden mit dünnem Balken.
- Listen: jede aktive Blockliste und jede aktive fertige Liste zeigt "x Treffer heute" (letzte 24 Stunden, alle
  Nodes). Query-Log: neue Spalte `block_list`, wird beim Start automatisch ergänzt, ältere Einträge bleiben ohne Liste.
- Updates: das Dashboard lädt nach einem Update von selbst die neue Version (Service Worker und Caches einmal
  geleert), kein Shift+F5 mehr nötig.
- Einstellungen: "Gespeichert" erst nach Bestätigung durch den Server, ein fehlgeschlagenes Speichern behält die
  Änderungen, zeigt einen Fehler und versucht es automatisch weiter.
- Benutzer: Passwort zurücksetzen, 2FA zurücksetzen und Löschen in eigenen Dialogen statt Browser-Abfragen.
- Tagesuhr: am Handy wählt Antippen in der Viertelstunden-Ansicht die ganze Stunde, Halten und Wischen einzelne
  Viertelstunden.
- Barrierefreiheit: einheitliche Segment-Schalter, Konto-Menü als einfaches Aufklapp-Element.

## [0.56.0-rc1] - 2026-12-04 (Beta)

- Neu: komplett neues Dashboard **Horizont**. Neue Schriften (lokal mitgeliefert, keine Google Fonts mehr), helles
  und dunkles Design mit Umschalter oben, Navigation als Leiste mit sechs Bereichen, Unterseiten als Reiter,
  "Alle Bereiche" mit `Strg K`. Am Handy schwebende Tab-Leiste unten.
- Übersicht: **Tagesuhr** der letzten 24 Stunden. Strahlen je Stunde oder Viertelstunde, innen geblockt, außen
  durchgelassen. Überfahren zeigt einen Zeitraum in der Uhrmitte (Anfragen, geblockt, Cache, Median), Klicken hält ihn
  fest, Ziehen wählt mehrere. Aktivste Geräte und meistgeblockte Domains folgen dem Zeitraum. Tastatur und Touch.
- Übersicht: im Cluster zeigt die Uhr standardmäßig alle Nodes, umschaltbar auf einzelne Nodes.
- Übersicht: "Gerade eben", "Zuletzt geblockt" mit Freigeben, Schutz, Cluster und Resolver auf einen Blick.
- Hochverfügbarkeit: neue Ansicht **Last je Node**. Je Node beantwortet, geblockt, Cache, Upstream, Median, Geräte,
  Anteil und Verlauf über 24 Stunden, Zeitraum 1, 6 oder 24 Stunden.
- Protokoll: jede Zeile erklärt ihre Entscheidung, Weg der Anfrage als Stationen, Detail rechts oder als Sheet am
  Handy, Filter in einem Panel, `?q=` in der Adresse füllt die Suche vor.
- Listen, Geräte, Schutz, Einstellungen und Systemseiten im neuen Stil, alle Funktionen bleiben.
- Einstellungen: Speichern-Leiste mit Verwerfen, Upstream-Test je Server.
- Neue Schnittstellen: `/api/stats/clock`, `/api/stats/range`, `/api/cluster/stats` (nur lesend, aus dem
  Protokoll).
- Sicherheit: Content-Security-Policy erlaubt keine Google-Fonts-Hosts mehr.

## [0.55.0] - 2026-12-04

Alles aus den Betas 0.54.0-rc1 bis 0.55.0-rc6 in einer stabilen Version.

- Neu: Modul **JustHome** (standardmäßig aus, unter Einstellungen > Module). Startseiten fürs Heimnetz, jede unter
  eigener Adresse wie `home.justdns`. JustDNS beantwortet den Namen selbst und liefert die Seite auf Port 80/443 aus,
  ohne Rewrite und ohne zusätzlichen Webserver. Im HA-Cluster liefert jeder Node die Portale selbst aus.
- JustHome: Portal-Seite „Glas und Tiefe“ mit Uhr, Gruß, Milchglas-Gruppen über einer Landschaft oder eigenem Foto,
  Kacheln in drei Größen, Dock für bis zu 6 Lieblingsdienste, Suche mit `/`.
- JustHome: gestaltet wird direkt auf der Seite („Bearbeiten“ an der Portal-Karte, nur Admins): Wackelmodus, halten und
  ziehen, Kachel-Menü, Galerie mit Diensten aus deinen DNS-Rewrites, Hintergrund, Glas, hell oder dunkel. Der alte
  Baukasten ist weg; Name, Adresse und Zugriff stehen unter „Einstellungen“ an der Portal-Karte.
- JustHome: Erreichbarkeit pro Kachel (Port-Prüfung jede Minute) ist der einzige Live-Wert: online oder offline mit
  Antwortzeit. Portale offen im Heimnetz oder nur mit Login, neue Rolle **Nur JustHome**.
- Neu: **Raspberry Pi (64-Bit)**. Images für `linux/amd64` und `linux/arm64`, Ein-Klick-Update und Cluster-Update auch
  auf dem Pi. Automatische Sicherung auf arm64 nur über Samba, nicht NFS. Neue Anleitung für den Pi.
- Update: kein Passwort mehr nötig. Die Sicherung vor dem Update verschlüsselt der Server selbst mit dem Node-Schlüssel.
  Ein Passwort braucht nur der freiwillige Download der Wiederherstellungsdatei.
- Update: eine neue Version wird erst angeboten, wenn ihr Image in der Registry fertig ist.
- RAM: ausgeschaltete Blocklisten fliegen aus dem Speicher, freigegebener Speicher geht ans System zurück. Der
  Speicher der Abfrage-Datenbank richtet sich ohne Container-Limit nach dem RAM des Hosts.

## [0.55.0-rc6] - 2026-12-03 (Beta)

- Update: Eine neue Version wird erst angeboten, wenn ihr Image in der Registry fertig ist. Bisher erschien sie schon
  direkt nach dem Tag auf GitHub, und das Update schlug beim Herunterladen fehl. Ist die Registry nicht erreichbar,
  bleibt es beim bisherigen Verhalten.
- JustHome: neue Portal-Seite „Glas und Tiefe“. Uhr und Gruß, Gruppen aus Milchglas über einer Landschaft (Berge, See,
  Dünen, Wald, Ruhig oder eigenes Foto), tagsüber hell, nachts mit Sternen. Suche mit `/`, Enter, Esc.
- JustHome: Kacheln in drei Größen (klein, mittel, groß) und ein Dock für bis zu 6 Lieblingsdienste.
- JustHome: einziger Live-Wert ist die Erreichbarkeit, pro Kachel schaltbar: online oder offline mit Antwortzeit.
  Kacheln ohne Prüfung zeigen kein Statuszeichen.
- JustHome: neuer Konfigurator direkt auf der Seite („Gestalten“ an der Portal-Karte, nur Admins). Wackelmodus: Kacheln,
  Gruppen und Dock halten und ziehen, Kachel antippen für Größe, Name, Adresse, Symbol, Farbe, Prüfung und Dock. Galerie
  mit im Netz gefundenen Diensten, eigener Adresse, Hintergrund, Glas-Unschärfe und Deckkraft, hell oder dunkel (Gerät,
  Uhrzeit, fest). Rückgängig nach Entfernen, Vorschau, Abbrechen mit Rückfrage.
- JustHome: Hintergrundfoto wird im Browser verkleinert (max 600 KB pro Portal, 2 MB gesamt).

## [0.55.0-rc5] - 2026-12-03 (Beta)

- Update: kein Passwort mehr nötig. Die Sicherung vor dem Update verschlüsselt der Server selbst mit dem Schlüssel
  der Node (gilt auch für Node- und Cluster-Update). Ein Passwort fragt nur noch der aufklappbare, freiwillige
  Download der Wiederherstellungsdatei ab.
- Wiederherstellen: Sicherungen vor dem Update ohne Passwort lassen sich auf derselben Node ohne Passwort einspielen.

## [0.55.0-rc4] - 2026-12-03 (Beta)

- JustHome: Portal-Adressen enden jetzt fest auf `.justdns` (z. B. `home.justdns`). Den Teil davor kann man im
  Baukasten ändern. Bestehende Adressen wie `home.lan` werden beim Update automatisch umgestellt.
- JustHome: Links im Portal öffnen sich in einem neuen Tab.
- JustHome: neue Portal-Seite im Stil eines Klingelbretts. Links das Hausschild mit Name, Gruß, einem Satz zum Zustand
  (nennt den ausgefallenen Dienst beim Namen) und Suche, rechts die Dienste als Namensschilder mit Klingel: grün mit
  Antwortzeit, rot „aus“ mit „Antwortet seit … nicht“, „?“ für ungeprüft. Suche per Tastatur (Pfeiltasten, Enter),
  Hell- und Dunkel-Modus nach System, neue Login-Seite.
- JustHome: Schriften (Bricolage Grotesque, Hanken Grotesk, IBM Plex Mono) werden lokal mitgeliefert, keine externen
  Anfragen.

## [0.55.0-rc3] - 2026-12-03 (Beta)

- JustHome: Erreichbarkeits-Prüfung nutzt zuerst die eigenen DNS-Rewrites. Bisher lief sie im Container über die
  öffentliche Adresse und meldete Dienste hinter einem Reverse Proxy fälschlich als nicht erreichbar.
- JustHome: Der Fertig-Dialog beim ersten Portal prüft kurz nach, ob Port 80 läuft, statt fälschlich „sobald Port
  80 aktiv ist" zu melden.

## [0.55.0-rc2] - 2026-12-03 (Beta)

- JustHome: keine Eingaben mehr für IP oder Adresse. Die eigene IP wird erkannt, die Portal-Adresse automatisch
  vergeben (`home.lan`, weitere `<name>.home.lan`), bleibt beim Umbenennen gleich, weicht eigenen Rewrites aus.
- JustHome: Dienst-Adressen ohne `http://` werden ergänzt (z. B. `nas.lan:5000`).
- JustHome: Falsche Warnung „Portal-Webserver läuft nicht" behoben. Die Portale laufen im JustDNS-Dienst auf Port
  80/443 mit, die Warnung kommt nur noch, wenn dieser Port wirklich nicht aktiv ist.
- JustHome: überarbeitete Oberfläche und Texte.
- Anleitung JustHome: automatische Adresse, Abschnitt zum HA-Cluster (jeder Node liefert die Portale selbst aus).

## [0.55.0-rc1] - 2026-12-03 (Beta)

- Neu, nur in Beta-Versionen: Modul **JustHome**. Startseiten fürs Heimnetz, jede unter eigener Adresse
  (z. B. `home.lan`). JustDNS legt den DNS-Eintrag selbst an und liefert die Seite über den Webserver der
  Block-Seite (Port 80/443) aus, auch wenn die Block-Seite aus ist.
- JustHome: Baukasten mit Drag and Drop, Abschnitten und Icon pro Eintrag (Symbol, Dienst-Logo, Emoji,
  Buchstabe, eigenes Bild), Vorschläge aus den DNS-Rewrites.
- JustHome: Portale öffentlich im Heimnetz oder nur mit Login, optional auf bestimmte Benutzer beschränkt.
  Neue Rolle **Nur JustHome**: darf Portale öffnen, aber nicht ins Dashboard.
- JustHome: Erreichbarkeit pro Eintrag (Port-Prüfung jede Minute), grün/rot auf der Portal-Seite.
- Neue Anleitung **JustHome**.

## [0.54.0-rc3] - 2026-12-02 (Beta)

- RAM: Eine abgeschaltete Blockliste wird jetzt aus dem Speicher geworfen, außer eine Gruppe, ein Gerät oder ein
  gerade aktiver Zeitplan schaltet sie ein. Bisher blieb sie bis zum Neustart geladen. Beim Wieder-Einschalten wird
  sie einmal neu eingelesen.
- RAM: Frei gewordener Speicher geht nach dem Umbau der Listen ans System zurück (`malloc_trim`), statt im Prozess
  zu bleiben.

## [0.54.0-rc2] - 2026-12-02 (Beta)

- Automatisches Backup auf dem Raspberry Pi (arm64): NFS wird nicht mehr angeboten, nur noch Samba. Ein
  Hinweis in der Karte erklärt warum. Ist noch NFS eingestellt (z. B. aus einem Cluster), weist die Karte darauf
  hin, und das Speichern mit NFS wird mit einer klaren Meldung abgelehnt.
- Pi-Anleitung und Backup-Anleitung: deutlicher Hinweis, dass auf dem Pi keine Backups per NFS möglich sind.

## [0.54.0-rc1] - 2026-12-02 (Beta)

- Neu: **Raspberry Pi (64-bit).** Images für `linux/amd64` und `linux/arm64`, Docker zieht die passende Variante
  selbst. Update per Klick und „Ganzen Cluster aktualisieren" funktionieren auch auf dem Pi und in gemischten
  Clustern. Unterstützt: Pi 5, Pi 4, Pi 400, CM4/CM5, knapp auch Pi 3 B/B+ (1 GB). Nicht unterstützt: Pi Zero 2 W
  (512 MB RAM) und 32-bit-Systeme.
- Auf arm64 ist das automatische Backup per NFS nicht enthalten, Samba/SMB funktioniert.
- Neu: Anleitung **JustDNS auf dem Raspberry Pi**, vom leeren Pi bis zum laufenden Filter.
- Protokoll-Datenbank: Ohne Speicherlimit für den Container richtet sich ihr Speicher jetzt nach dem RAM des Hosts
  (ein Viertel, 128 bis 512 MB). Hosts ab 2 GB RAM bleiben bei 512 MB.

## [0.53.1] - 2026-11-30

- Audit-Log: Eine Änderung der Einstellungen nennt jetzt die geänderten Felder (bei Schaltern mit neuem Wert,
  nie Secrets). Übernimmt eine Node Einstellungen aus dem Cluster, steht das ebenfalls im Log, als „Einstellungen
  aus dem Cluster übernommen".

## [0.53.0] - 2026-11-30

- Neu: **Modul Conditional Forwarding.** Ausgewählte Zonen oder Netze an eigene DNS-Server schicken: lokale
  Gerätenamen an den Router (z. B. `fritz.box`), Rückwärts-Auflösung für das LAN, Firmen-/VPN-/Active-Directory-
  Domains oder Tailscale. Jede Regel hat ein bis vier Ziel-Server, die der Reihe nach probiert werden (DNS, DoT
  oder DoH), gilt für alle Clients oder für ausgewählte Geräte und Gruppen und legt fest, ob Filter und
  DNSSEC-Prüfung greifen. Vorlagen (FRITZ!Box, OPNsense/pfSense, UniFi, Tailscale, Active Directory, Router), ein
  Test-Dialog und eine kurze Anleitung helfen beim Einrichten. Einschalten unter Einstellungen, Module.
- Neu: **Gerätenamen aus der Rückwärts-Auflösung.** Mit einer Netz-Regel zeigt das Protokoll für Clients ohne
  eigenen Namen den Namen, markiert mit PTR. Abgefragt werden nur private Adressen, gespeichert wird nichts
  dauerhaft.
- Das Modul ist standardmäßig aus; ohne Einschalten ändert sich nichts. Die Regeln synchronisieren von der
  Hauptnode auf alle Nodes.

## [0.52.1] - 2026-11-29

- Behoben: **Alarme für beobachtete Netze kommen einmal.** Im Cluster alarmierte jede Node auch für die
  Anfragen, die sie von den anderen Nodes übernommen hatte, derselbe Kontakt wurde mehrfach gemeldet.
  Jede Node prüft jetzt nur ihre eigenen Anfragen.
- Behoben: **Entscheidung einer anderen Node.** Ein Protokolleintrag, den eine andere Node beantwortet hat,
  zeigte "Kein Trace gespeichert (älterer Eintrag)". Jetzt steht dort, welche Node entschieden hat und dass
  der Trace dort liegt.
- Geändert: **Hilfetexte korrigiert** für Expertenmodus, DoT/DoH-Hostname, automatisches Backup, Zeitzone,
  Listen-Vorlagen und Sperrseite, und der Button zum Blocken einer einzelnen Domain auf der
  Privatsphäre-Seite ist richtig beschriftet. Das Image deklariert jetzt auch die Sperrseiten-Ports 80 und 443.
- Doku: das gesamte Handbuch wurde gegen den aktuellen Stand geprüft, einschließlich des
  Hauptnode-Modells für die Hochverfügbarkeit.

## [0.52.0] - 2026-11-29

Grosses Fehler- und Stabilitaets-Release: der gesamte Code wurde bereichsweise geprueft und jeder Befund
behoben. Alles migriert von selbst, von Hand ist nichts zu tun.

- Behoben: **Speichern einer Einstellung schaltet keine anderen mehr ab.** Die Einstellungsseite schickte nur
  einen Teil der Einstellungen, der Server setzte den Rest auf Standard; dadurch konnten Phishing-Schutz,
  DoT/DoH, gesperrte Dienste, Geo-Watch und die Hauptnode zurueckspringen. Der Server aendert jetzt nur die
  gesendeten Felder, und die Seite speichert immer auf dem neuesten gespeicherten Stand.
- Behoben: **DNS bleibt unter Last und Angriff erreichbar.** Ein einzelner Verbindungsfehler stoppt den Server
  nicht mehr; TCP, DoT und DoH haben Timeouts und Verbindungsgrenzen, DoH-Anfragen werden vor dem Lesen auf
  Groesse geprueft, UDP-Arbeit ist begrenzt. Langsame Upstreams antworten nach 4 s mit SERVFAIL statt zu haengen.
- Behoben: **Internationale Domains (Punycode) werden geblockt.** Regeln fuer `xn--`-Namen und mit Umlauten
  eingetragene Regeln greifen jetzt. Das Query-Log zeigt Namen in ASCII-Form.
- Behoben: **Login-Haertung.** Parallele Logins koennen den Speicher nicht mehr erschoepfen, Fremde koennen das
  Audit-Log nicht fluten, ein Konto laesst sich nicht mehr von einer Stelle aus fuer alle sperren, Schreibzugriffe
  von fremden Seiten werden abgelehnt, die Ersteinrichtung ueber einen Reverse Proxy nur noch ausdruecklich.
- Behoben: **MFA.** MFA-Einrichtung starten schaltet ein aktives MFA nicht mehr ab; der HA-Sync-Schluessel wird
  nur nach erneuter Passworteingabe angezeigt.
- Behoben: **Zeitplaene und Gruppen.** Ein Zeitplan auf ein Geraet behaelt die Sperren seines Bereichs und seiner
  Gruppe.
- Behoben: **Listen.** Ein Feed, der ploetzlich nichts oder eine Fehlerseite liefert, behaelt seine letzte gute
  Fassung, zu grosse Feeds schlagen fehl statt abgeschnitten zu werden, Hosts-Dateien mit mehreren Namen oder
  Kommentaren pro Zeile werden vollstaendig gelesen, fehlgeschlagene Downloads werden nach Minuten wiederholt,
  unveraenderte Feeds loesen keinen Neuaufbau mehr aus.
- Behoben: **Speicher.** Listen-Refreshes halten nicht mehr alle Feeds doppelt, entfernte Feeds werden
  freigegeben, der Query-Log-Puffer bleibt bei voller Platte begrenzt.
- Behoben: **Backups.** Uploads laufen erst unter einem Zwischennamen, ein abgebrochener Transfer ersetzt nie ein
  gutes Backup; fehlgeschlagene Backups werden frueher wiederholt, ein haengender Share bricht nach Timeout ab.
- Behoben: **Updates.** Der Updater prueft, ob die neue Version gesund startet, und rollt sonst auf die vorige
  zurueck. Der Healthcheck meldet jetzt einen haengenden Hintergrund-Task.
- Behoben: **Hintergrund-Tasks** erholen sich von Fehlern, statt still stehen zu bleiben.
- Behoben: **UI.** Downloads kommen zuverlaessig an, ein falsches Passwort auf der Konto-Seite meldet nicht mehr
  ab, Editor-Seiten sind auf Followern schreibgeschuetzt, HA-Fehler werden angezeigt, nach einem Update laedt die
  Seite in die neue Version.
- Geaendert: eine beschaedigte Query-Log-Datei wird als `*.corrupt-<Zeit>` beiseitegelegt und neu begonnen,
  statt dass der Server nicht startet.

## [0.51.0] - 2026-11-29

Grosses Stabilitaets-Release auf dem Weg zu 1.0: Hochverfuegbarkeit und Updates wurden durchgehend geprueft
und gehaertet. Alles migriert beim ersten Start von selbst, von Hand ist nichts zu tun.

- Behoben: **Daten ausserhalb des Volumes.** Geraete, Gruppen, Zeitplaene, Audit-Log und Berichte liegen jetzt
  bei jeder Installation (`docker run`, Unraid, Portainer) in `/data`, nicht nur mit unserer Compose-Datei.
  Vorher lagen sie im Container und gingen bei jedem Update verloren. Installationen ohne Docker verschieben
  die alten Dateien beim ersten Start automatisch ins Datenverzeichnis.
- Behoben: **Fehlender `/keys`-Mount.** Die `docker run`-Beispiele mounten jetzt `/keys`. Fehlt der Schluessel,
  die Konfiguration ist aber schon verschluesselt, stoppt JustDNS mit klarer Meldung statt einen neuen
  Schluessel zu erzeugen.
- Behoben: **Unlesbare Zustandsdateien bleiben erhalten.** Eine beschaedigte `ha.json` oder `reports.json` wird
  als `.bad-<Zeit>` aufbewahrt statt ueberschrieben; HA startet dann ausgeschaltet.
- Behoben: **Beitritt einer frischen Node** ueberschreibt den Cluster nicht mehr mit ihren Standardwerten.
- Behoben: **Entfernen und Wiederaufnehmen von Nodes.** Eine entfernte Node kann von beiden Seiten wieder
  beitreten; eine ausgetretene Node wird nicht mehr still zurueckgeholt. Wird die Hauptnode entfernt, wird
  die Eintragung geloescht, die anderen Nodes bleiben nicht schreibgeschuetzt. Eine Node, die einem anderen
  Cluster beitritt, vergisst ihre alte Hauptnode.
- Behoben: **Anfragen und Logins auf Followern.** Freigabe-Anfragen auf einem Follower kommen bei der Hauptnode
  an, und ein dort benutzter Recovery-Code bleibt ueberall verbraucht.
- Behoben: **Lange offline.** Eine Node, die ueber 30 Tage weg war, uebernimmt beim Zurueckkommen einmalig den
  Stand des Clusters, damit zwischenzeitlich Geloeschtes nicht wiederkommt.
- Behoben: **Aenderungen waehrend eines Syncs** gehen nicht mehr verloren, und ein Absturz mitten im Sync macht
  den uebernommenen Stand nicht mehr zur lokalen Aenderung.
- Behoben: **Updates im Cluster nacheinander.** Eine aeltere Node behaelt Daten einer neueren, die sie nicht
  lesen kann, und reicht sie unveraendert weiter statt sie zu loeschen; unbekannte Listentypen einer neueren
  Version verhindern den Start nicht mehr.
- Behoben: **Backups im Cluster ohne Hauptnode** schreibt nur noch eine Node, damit der Verlauf auf dem Share
  nicht verkuerzt wird.
- Neu: **Uhrzeit-Abweichung wird benannt.** Weichen die Uhren zweier Nodes um mehr als 60 s ab, zeigt die
  HA-Ansicht das statt eines Auth-Fehlers.
- Neu: **Hinweis beim Beitritt.** Der Beitrittsschritt sagt, dass ein Cluster mit Hauptnode der neuen Node
  immer seine Konfiguration gibt.
- Neu: **Datenformat-Marker** (`/data/.justdns-format`), damit kuenftige Versionen einen schaedlichen Rollback
  ablehnen koennen. Query-Log-Schreiben uebersteht jetzt einen Rollback auf diese oder eine neuere Version.
- Rollback-Hinweis: unter v0.48.1 ist `ha.json` nicht lesbar, unter v0.47 keine IP-Listen. Im Cluster zuerst
  die Follower, dann die Hauptnode aktualisieren.

## [0.50.0] - 2026-11-29

- Behoben: **Entfernte Node verlaesst den Cluster wirklich.** Wurde auf der Hauptnode eine Node entfernt,
  fiel sie nur bei den uebrigen Nodes raus; die entfernte Node synchronisierte weiter und zeigte noch den
  Cluster. Jetzt wird sie direkt benachrichtigt, und war sie offline, verlaesst sie den Cluster beim
  naechsten Sync, sobald sie die Entfernung sieht. Eine Node ohne Peers bleibt bearbeitbar, statt als
  Follower auf eine Hauptnode zu warten, die sie nicht mehr erreicht.
- Neu: **HA-Schritte korrigieren.** Im HA-Assistenten oeffnen sich erledigte Schritte per Klick auf den
  Titel wieder, vorausgefuellt, damit sich etwa ein Tippfehler in der Adresse ohne Neustart beheben laesst.
- Geaendert: **Aufgeraeumter Erststart.** Der Einrichtungs-Start zeigt zwei klare Optionen mit Icon und
  Kurztext, die Titel sind wieder lesbar, und das JustDNS-Ring-Logo ersetzt den Punkt (Login, Einrichtung,
  Seitenleiste).
- Doku: **Links zur Docker-Installation.** Der Schnellstart verlinkt die offiziellen Docker-Anleitungen
  fuer Debian, Ubuntu und andere Linux-Distributionen.

## [0.49.5] - 2026-11-29

- Behoben: **Hauptnode verschwindet nicht mehr.** Hatte die Hauptnode selbst ihre Eintragung verloren,
  synchronisierte sie weiter "keine Hauptnode", die anderen Nodes uebernahmen das und die Eintragung war
  clusterweit weg. Jetzt gewinnt auf jeder Node immer die neueste ausdrueckliche Wahl, der Cluster heilt
  sich beim naechsten Sync selbst.
- Behoben: **Warnungen "could not persist HA state".** Zwei gleichzeitige Speichervorgaenge teilten sich
  eine Temp-Datei; jetzt laufen sie nacheinander, kein HA-Zustand geht mehr verloren.
- Behoben: **HA-Zustand ausserhalb des Volumes.** Das Image setzt jetzt `JUSTDNS_DATA_DIR=/data`, damit
  Setups ohne unsere Compose-Datei (Unraid, `docker run`) `ha.json` und die Node-ID ueber Updates behalten.
- Behoben: **GeoIP fehlte in 0.49.4.** Die mitgelieferten DB-IP-Datenbanken werden wieder geladen.

## [0.49.4] - 2026-11-29

- Behoben: **Release-Image baut wieder.** Das Image zu 0.49.3 wurde nie veroeffentlicht, weil der
  Build-Cache nicht starten konnte; 0.49.4 enthaelt dieselben Aenderungen (kompakte Strg+K-Feature-Suche)
  mit funktionierendem Build.

## [0.49.3] - 2026-11-29

- Geaendert: **Feature-Suche (Strg+K) als kompakte Befehlsliste.** Breitere Palette, eine Zeile pro Treffer
  (Icon, Name, kurze Beschreibung), gruppiert nach Bereich, markierte Zeile hervorgehoben, Tastenhinweise
  unten. Behebt Suchfeld und Liste, die aus dem Dialog ragten, und die helle Scrollleiste; am Handy laeuft
  nichts mehr ueber den Rand.

## [0.49.2] - 2026-11-28

- Geaendert: **Update-Pruefung laeuft jetzt von selbst.** Die Hintergrund-Pruefung, die nach einer neueren
  Version schaut, lief frueher alle sechs Stunden — viel zu selten, um sich darauf zu verlassen. Jetzt
  prueft sie alle drei\u00DFig Minuten, und das Oeffnen der System-und-Diagnose-Seite loest ebenfalls immer
  eine frische Pruefung aus (es sei denn, eine lief gerade erst — innerhalb von f\u00FCnf Minuten wird GitHub
  nicht erneut angefragt). Ergebnis: Was die Seite zeigt, ist aktuell.

## [0.49.1] - 2026-11-28

- Neu: **Alles auf einen Griff: der Feature-F\u00FChrer.** Ein durchsuchbarer Katalog \u00FCber jedes Feature deiner
  Box \u2014 \u00F6ffne ihn mit der Lupe in der Kopfzeile, dem Eintrag \u201EAlles entdecken\u201C in der Seitenleiste oder
  Strg/Cmd+K von \u00FCberall. Tippe einen Namen oder ein Stichwort (\u201ETracker\u201C, \u201EBackup\u201C, \u201EZertifikate\u201C), sieh,
  was JustDNS kann, springe direkt hin \u2014 und folge dem \u201EMehr dazu\u201C-Link in den passenden Leitfaden auf GitHub,
  in deiner Sprache. Gefiltert auf das, was deine Rolle erreichen kann: ein Viewer wird nie auf eine Seite
  geschickt, die ihm verschlossen ist.
- Neu: **\u201ENeu in dieser Version\u201C nach jedem Update.** Bringt ein Release etwas Neues, nennt eine ruhige Karte
  auf der \u00DCbersicht es, verlinkt direkt hin und merkt sich dein Ausblenden pro Version \u2014 sie kommt nie wieder
  f\u00FCr eine Version, die du schon gesehen hast. Erstinstallationen sehen keine Karte: Dort ist alles neu, und
  der F\u00FChrer deckt die Entdeckung ab.

## [0.49.0] - 2026-11-27

- Neu: **15 weitere fertige Listen im Katalog.** Werbung: OISD Small, OISD Big,
  StevenBlack Unified, Hagezi Pop-Up Ads. Tracking: Hagezi Windows/Office-, Samsung-,
  LG webOS-, Amazon-, Xiaomi- und TikTok-Telemetrie, Frogeye First-Party-Tracker
  (CNAME-getarnt). Malware: URLhaus Malware-Domains, Phishing Filter, Phishing Army,
  Hagezi Fake. Jede mit Fehlalarm-Einstufung, keine standardmaessig aktiv.

## [0.48.4] - 2026-11-27

- Behoben: **Eine Liste aktivieren sagt dir jetzt, wie es ausging.** Ein Feed einzuschalten
  liess seine Zeile frueher ewig auf "wird geladen …" stehen — der Download laeuft im
  Hintergrund, und die Seite erfuhr nie davon. Die Zeile loest jetzt von selbst auf: gruen mit
  ihrer Domain-Anzahl, wenn der Feed da ist, rot, wenn seine Quelle versagt hat. Die NRD-Feeds
  der Phishing-Seite bekommen dieselbe Statuszeile unter ihrem Schalter.
- Behoben: **Deep-Links in Admin-Bereiche erklaeren sich.** Wer ohne Admin-Rechte einem
  Lesezeichen oder geteilten Link in einen Admin-Bereich folgte, landete stumm auf der
  Uebersicht — das sah aus wie ein kaputter Link. Jetzt gibt es eine kurze "Kein Zugriff"-Seite
  mit der eigenen Rolle und dem Weg zurueck — und auf einer Read-Only-Cluster-Node den Hinweis,
  wo der Cluster verwaltet wird.
- Behoben: **Dialoge halten die Tastatur bei sich.** Die Bestaetigungsdialoge fuer destruktive
  Aktionen (Loeschen, Updaten, Cluster-Rollout) fangen Tab jetzt genau so ein wie die grossen
  Modaldialoge es immer taten und geben den Fokus beim Schliessen an den Ausloeser zurueck —
  kein Tabben mehr in die Seite hinter dem Overlay.
- Geaendert: **Die Uebersetzungskataloge werden von der CI bewacht.** Ein neuer Check haelt
  beide Sprachen im Takt — gleiche Keys, uebereinstimmende Platzhalter, kein Aufruf eines
  unbekannten Keys — und eine erste Raeumaktion entfernte 37 tote Eintraege, die sich ueber die
  Zeit angesammelt hatten.

## [0.48.3] - 2026-11-27

- Behoben: **Mehrere Listen gleichzeitig aktivieren bringt die Box nicht mehr
  um.** Eine fertige Liste einzuschalten hieß frueher: jeden aktiven Feed von der
  Platte neu lesen und seine komplette Domain-Menge kopieren — einmal fuer den
  Blocker, nochmal fuer die Geraete-Policies, tief kopiert fuer jede Gruppe und
  jedes Geraet — waehrend die alten Mengen noch im Speicher lagen und die neuen
  Feeds parallel herunterluden. Auf einer kleinen Box konnte das Stapel nach
  Gigabyte greifen, und der Container starb an seinem Speicher-Limit: JustDNS war
  weg, bis du neu gestartet hast. Ein Feed wird jetzt einmal geparst und geteilt:
  Blocker, Policy-Engine und jede Geraete-Policy referenzieren dieselbe Menge,
  statt Kopien davon zu halten. Feeds werden Zeile fuer Zeile gelesen, sodass der
  volle Text einer Liste nie neben seiner Menge im Speicher liegt. Downloads
  laufen nacheinander statt nebeneinander, und Policy-Neuaufbauten werden
  serialisiert. Drei Listen hintereinander schalten ist jetzt ein paar
  Referenz-Vertauschungen, nicht drei komplette Neu-Materialisierungen.

## [0.48.2] - 2026-11-27

- Geaendert: **Update jetzt auch vom Handy aus startbar.** Das Ein-Klick-Update begann
  bisher immer mit einem Browser-Download der Wiederherstellungsdatei — auf dem Handy
  laeuft der in der Web-App ins Leere und machte den ganzen Vorgang unbrauchbar. Der
  Download ist jetzt ein deutlich freiwilliger Schritt im Dialog, und **Update starten**
  laeuft ohne ihn. An der Sicherheit aendert das nichts: der Server schreibt vor jedem
  Update seine eigene verschluesselte Sicherung auf die Platte — ganz gleich, ob du
  zusaetzlich eine Kopie herunterlaedst. Das rollierende Cluster-Update bekommt dieselbe
  Behandlung: seine Dialoge bieten den optionalen Download jetzt als Knopf an, das
  Update wartet nie dahinter.

## [0.48.1] - 2026-11-26

- Behoben: **Haertung aus einem zweiten kompletten Security-Review.** Mehrere
  Schutzkorrekturen. Der gemeinsame Sync-Schluessel eines Hochverfuegbarkeits-Clusters
  liegt jetzt **im Ruhezustand verschluesselt** wie die anderen Geheimnisse; eine kopierte
  oder gestohlene Daten-Partition gibt den Schluessel, der allein den Cluster oeffnet,
  also nicht mehr her. Passwort-Pruefungen laufen vom Async-Thread auf den
  Hintergrund-Pool, und wiederholt fehlgeschlagene Anmeldungen werden zusaetzlich zum
  Nutzernamen **je Quell-Adresse** begrenzt — weder eine Flut paralleler Logins noch
  erfundene Nutzernamen in Serie koennen die Box ausbremsen oder zuspammen. Die
  Ersteinrichtung — das Anlegen des allerersten Admins — ist nur aus dem lokalen Netzwerk
  erreichbar. Ein Passwort-Reset, das Loeschen fremden MFAs oder das Entfernen eines Kontos
  meldet jetzt die uebrigen Sitzungen dieses Kontos ab, ein Reset als Reaktion auf eine
  kompromittierte Anmeldung greift also sofort. Die Anfrage-Warteschlange der Blockseite
  behaelt eine begrenzte Zahl Eintraege, der CSV-Report-Export neutralisiert Namen, die eine
  Tabellenkalkulation als Formel lesen wuerde, geplante SMB-Backups tragen das
  Share-Passwort nicht mehr auf der Kommandozeile, wo eine Prozessliste es sehen koennte,
  und jede gespeicherte Datei wird vor dem atomaren Ersetzen auf die Platte gespuelt — ein
  Crash hinterlaesst den alten oder den neuen Zustand, nie eine halb geschriebene Datei.
  Zwei Abhaengigkeits-Advisories (`cookie`, `url`) sind mit den Upstream-Updates behoben.
- Neu: **Ein `Secure`-Schalter fuer das Sitzungs-Cookie.** Liegt HTTPS vor deinem
  Dashboard (eigenes Zertifikat oder Reverse Proxy), setze `JUSTDNS_COOKIE_SECURE=1`, und
  das Login-Cookie wird nur noch ueber die verschluesselte Verbindung gesendet.
  Standardmaessig aus: ueber einfaches HTTP — der uebliche Weg zu einem Dashboard im
  Heimnetz — wuerde der Browser ein Secure-Cookie stillschweigend verwerfen.
- Neu: **Die Blockseite spricht Englisch, wenn der Browser es tut.** Ihre festen Texte —
  der Freigabe-Knopf, das Begruendungsfeld, die Bestaetigungen — folgen der
  Browsersprache des Besuchers, standardmaessig Deutsch. Deine eigene Ueberschrift und
  dein Text erscheinen immer wie geschrieben.

## [0.48.0] - 2026-11-25

- Neu: **Sehen, warum eine Anfrage geblockt wurde (Entscheidungs-Trace).** Jeder Eintrag im
  Anfrage-Protokoll haelt jetzt fest, welchen Weg der Resolver durch seine Entscheidungsstufen
  genommen hat. Oeffne einen Eintrag, und die Detailansicht zeigt die Stufen in Reihenfolge
  (Blockliste, Phishing, Quelle, CNAME-Enttarnung, Antwort-IP, DNSSEC, Antwort): die entscheidende
  Stufe ist hervorgehoben, die nur bestandenen Stufen klappen hinter einem Schalter weg, und ein
  Banner zeigt an, wenn die Schutz-Pause aktiv war. Ein farbiges Grund-Tag in der Zeile markiert die
  Ursache auf einen Blick (Blockliste, Threat-IP, Phishing oder eine Warnung). Die entscheidende Stufe
  verlinkt direkt auf die Seite, die sie verwaltet, sodass ein Fehlalarm nur einen Klick von der
  Korrektur entfernt ist. Der vollstaendige Trace liegt nur im dauerhaften Protokoll auf der Platte
  und wird bei Bedarf gelesen, kostet also keinen zusaetzlichen Arbeitsspeicher auf dem Anfrage-Pfad.

## [0.47.2] - 2026-11-24

- Geaendert: **Warnungen gehen sofort raus, sobald eine Bedrohung greift.** Der Benachrichtigungs-Webhook
  fuer einen Phishing- oder NRD-Block wartete bisher auf eine periodische Pruefung und konnte bis zu
  einer Minute brauchen. Ein Block weckt den Melder jetzt sofort, der Webhook kommt in Sekunden. Die
  periodische Pruefung bleibt als Fallback fuer die Bedingungen, die nicht an einen einzelnen Block
  haengen.
- Behoben: **Haertung aus einem kompletten Security-Review.** Mehrere Schutzkorrekturen: Listen-Feeds
  und Benachrichtigungs-Webhooks lassen sich nicht mehr auf interne Metadata- oder Link-Local-Adressen
  richten und folgen keinen Redirects mehr (SSRF-Schutz); ein Response-IP-Block erfasst jetzt auch eine
  AAAA-Antwort, deren Geschwister-A-Record auf der Blockliste steht; ein Read-Only-Follower nimmt keine
  Account-Aenderungen mehr an, die der autoritative Sync der Hauptnode sonst still zurueckgesetzt
  haette; und ein TOTP-Einmalcode laesst sich innerhalb seines Zeitschritts nicht mehr erneut einloesen.

## [0.47.1] - 2026-11-22

- Behoben: **Schutz pausieren gilt jetzt fuer den ganzen Cluster.** Wenn du den Schutz voruebergehend
  abschaltest (die Fehlersuche-Pause), pausierte bisher nur der eine Knoten, auf dem du warst. Ein
  Geraet, das mehrere Cluster-Knoten als DNS nutzt, traf darum nach kurzer Zeit einen Knoten, der nie
  pausiert hat, und der Schutz kam vor Ablauf des Timers zurueck. Der Pause-Ablaufzeitpunkt wird jetzt
  auf alle Knoten gespiegelt, sodass der Schutz ueberall aus bleibt, bis er ablaeuft. Weiterhin
  laufzeit-only: ein vollstaendiger Neustart loescht ihn. Das Pausieren leert jetzt auch den DNS-Cache,
  sodass ein Name, der aus einem veralteten oder leeren Cache-Eintrag beantwortet wurde, sofort frisch
  aufgeloest wird, statt bis zum Ablauf dieses Eintrags unerreichbar zu bleiben.
- Behoben: **Grosse Dienste haengen nicht mehr, wenn eine Response-IP-Liste aktiv ist.** YouTube und
  andere grosse Seiten wechseln staendig zwischen vielen CDN-Adressen, und eine Response-IP-Liste, die
  zufaellig eine davon markiert, verwarf diese Antwort und brachte den Dienst zum Haengen. Eine
  eingebaute Allowlist nimmt jetzt die veroeffentlichten IPv4-Bereiche der grossen Netze
  (Google/YouTube, Cloudflare, Fastly) immer vom Response-IP-Block aus. Sie ist dauerhaft aktiv,
  braucht keine Einrichtung, wird in der Listen-UI nicht angezeigt und greift nur, solange eine
  Response-IP-Liste aktiv ist. Eine direkte Schad-IP liegt nicht in diesem Raum und bleibt geblockt,
  und ein boesartiger Name hinter so einem CDN wird weiter vom normalen Namens-Block erfasst.
- Geaendert: **DNS-Chaff reicht hoeher und variiert staerker.** Der Intensitaets-Regler geht jetzt bis
  600 Schein-Abfragen pro Minute (vorher 120), und der Decoy-Pool ist auf rund 150 vielfaeltige
  Hostnamen gewachsen, damit der Cover-Traffic besser aufgeht.

## [0.47.0] - 2026-11-22

- Neu: **Antworten blockieren, die auf eine bekannte Schad-IP zeigen.** Eine neue Listenart enthaelt
  IPv4-Adressen und CIDR-Bereiche statt Domainnamen und wird gegen die Adressen geprueft, die ein
  Resolver zurueckgibt: Zeigt eine Antwort auf eine gelistete Adresse, wird die ganze Antwort mit der
  ueblichen Block-Antwort verworfen, sodass ein Name mit boesartiger Adresse auch dann gestoppt wird,
  wenn der Name selbst auf keiner Liste steht. Die fertige Liste "JustDNS Threat-IPs" (C2-, Dropper-
  und Malware-Adressen aus unserem Honeypot-Netz) ist im Katalog mit einem Klick dabei, und eigene
  IP-Listen lassen sich wie jeder andere Feed per URL einbinden. Vorerst nur IPv4.

## [0.46.3] - 2026-11-21

- Geaendert: **DACH-Blockliste in ihr neues Repository umgezogen.** Die JustDNS-DACH-Ergaenzung wird
  jetzt aus `justdns-blocklist` geladen (vorher `justdns-dach-blocklist`). Der Listeninhalt bleibt
  gleich, gespeicherte Abos funktionieren weiter, da sie den Preset-Key statt der URL speichern.

## [0.46.2] - 2026-11-21

- Behoben: **Einstellungen schalten sich im Cluster nicht mehr von selbst ab.** Schutzfunktionen wie
  der NRD-Block (newly registered domains), die Lookalike- und Homoglyph-Pruefung von URLs und das
  Privacy-Modul konnten von allein ausgehen, und die gewaehlte Primary (Hauptnode) konnte sich selbst
  loeschen. Im Cluster wird die Konfiguration nur auf der Primary bearbeitet, der Sync hat sie aber
  weiter in beide Richtungen per letztem Schreibzugriff zusammengefuehrt, sodass eine noch nicht
  konvergierte Node eine Einstellung clusterweit ueberschreiben konnte, nur weil sie etwas anderes
  speicherte. Die Primary ist jetzt autoritativ: jede andere Node spiegelt die Konfiguration der
  Primary und schiebt nie ihre eigene darueber. Ohne gesetzte Primary synct ein Cluster weiter in
  beide Richtungen wie bisher, das Festlegen einer Primary laesst eine Einstellung also halten.

## [0.46.1] - 2026-11-21

- Behoben: **Die festgelegte Primary (Hauptnode) setzt sich nicht mehr selbst zurück.** Im Cluster ist
  die gewählte Primary die einzige Node, die Konfiguration ändern darf; jede andere Node ist ein
  Read-only-Follower. Ein Sync-Race konnte diese Festlegung löschen: eine Node, die die Primary noch
  nicht kannte, stempelte bei jedem beliebigen Settings-Speichern ihre eigene leere Festlegung mit
  neuerer Zeit und gewann den Merge, sodass das ganze Cluster wieder ohne Primary dastand und jede
  Node wieder schreibbar wurde. Die Festlegung wird jetzt danach gereiht, wann sie explizit gesetzt
  wurde, nicht nach dem letzten Settings-Schreiben, sodass eine leere eine gewählte Primary nicht mehr
  überschreibt. Ein bewusstes Löschen der Primary greift weiterhin im ganzen Cluster.

## [0.46.0] - 2026-11-21

- Neu: **iOS-Profil für verschlüsseltes DNS.** Unter Einstellungen, Verschlüsselung gibt es jetzt
  einen Download für ein Konfigurationsprofil (`.mobileconfig`), das iOS und iPadOS auf den
  DNS-over-TLS-Endpunkt dieser Node zeigt. iOS hat keinen „Privates DNS"-Schalter wie Android; das
  Profil wird über Einstellungen, Allgemein, VPN & Geräteverwaltung installiert. Mit einem öffentlich
  vertrauten Zertifikat ist keine CA-Installation nötig.
- Behoben: **Die DoT/DoH-Schalter und das Umstellen des Zertifikats greifen jetzt sofort.** Vorher
  stieß jedes Speichern in diesem Bereich den vollen Richtlinien-Neuaufbau an (Millionen Domains aus
  den Feeds neu materialisiert), obwohl nur ein TLS-Listener an- oder ausgeht. Der Neuaufbau läuft
  jetzt nur noch, wenn sich wirklich ein Feld der DNS-Engine ändert.

## [0.45.0] - 2026-11-20

- Neu: **Privatsphäre-Modul.** Ein optionales Modul, das inaktiv bleibt, bis du es einschaltest,
  sodass eine Node ohne das Modul keine zusätzliche Leistung braucht. Standardmäßig aus, aktivierbar
  unter Einstellungen, Module. Es ergänzt die Privatsphäre-Seite um zwei Dinge. Der
  **Überwachungs-Graph** zeigt als **Heatmap** (Gerät × Firma) und **Rangliste**, wer in deinem
  Netzwerk wie oft mit welcher Tracker-Firma spricht, und trennt ein einzelnes Gerät per Tipp von
  einer Firma; die Ansicht bleibt auch bei vielen Geräten und Firmen lesbar. **DNS-Chaff** sendet
  einen stetigen Strom unauffälliger Schein-Abfragen an die Upstreams, damit dein echter Abfrage-Strom
  von außen schwerer zu profilieren ist; ein einzelner Regler stellt die Rate. Die Schein-Abfragen
  tauchen nie im DNS-Protokoll auf, das weiter nur zeigt, was deine Geräte wirklich abgefragt haben;
  sie haben ein eigenes Protokoll im Modul.
- Das Hintergrund-Profil des Moduls streamt den Verlauf jetzt zeilenweise in die Auswertung, statt
  den ganzen Scan auf einmal in den Speicher zu laden, damit das Modul auch auf kleinen Nodes keinen
  OOM mehr auslöst.

## [0.44.1] - 2026-11-20

- Behoben: **Ein Beta-Update bleibt nicht mehr still hängen, wenn eine Node einen veralteten
  Updater-Sidecar hat.** Der Updater-Sidecar ist ein eigenes Image, getrennt von der App, und wird vom
  Ein-Klick-Update nicht mit aufgefrischt. Dadurch konnte eine Node einen älteren Sidecar behalten, der
  Vorabversionen (-rc) nicht kennt und sie ohne Rückmeldung als „invalid version" ablehnt. Im Cluster
  wartete der rollende Update dann auf einen Follower, der nie zurückkam. Der Sidecar meldet jetzt im
  Heartbeat, was er kann; die App lehnt ein Beta-Update vorab mit einem klaren Hinweis ab, den Sidecar
  aufzufrischen, und der Beta-Kanal zeigt eine Warnung, wenn der Sidecar zu alt ist. Ein Follower
  wirft denselben Fehler, sodass der Cluster-Update der Hauptnode in Sekunden abbricht statt erst nach
  dem Node-Timeout.

## [0.44.0] - 2026-11-20

- Neu: **Release-Kanäle (Stable und Beta).** Jede Node kann dem Stable-Kanal folgen (geprüfte
  Releases, Standard) oder dem Beta-Kanal, der zusätzlich Vorabversionen zum Testen bezieht. Der
  Kanal gilt pro Node und wird nicht im Cluster gesynct, sodass eine einzelne Node einen Build testen
  kann, bevor er alle erreicht. Einstellbar unter System, Update.

## [0.43.2] - 2026-11-20

- Behoben: **Das Speichern der Auto-Backup-Verbindung schießt die Node nicht mehr per OOM ab.** Jeder
  Einstellungs-Speichervorgang baute die kompletten Block- und Phishing-Sets aus den aktiven Feeds
  (Millionen Domains) neu auf, auch wenn die Änderung nichts mit DNS zu tun hatte, etwa das Speichern
  des Backup-Ziels oder das Festhalten eines Backup-Laufs. Auf einer speicherbegrenzten Node konnte
  dieser Rebuild über das Limit schießen und den Resolver neu starten. Ein Speichern, das nur
  Backup-Ziel, Alarm-Webhook oder Metrics-Token betrifft, überspringt den Rebuild jetzt komplett.

## [0.43.1] - 2026-11-19

- Behoben: **Ein geplantes Backup schießt die Node nicht mehr per OOM ab.** Auf einer
  speicherbegrenzten Node baute, versiegelte und lud das Backup die komplette Konfiguration hoch und
  hielt dabei mehrere Vollkopien gleichzeitig im Speicher, was eine knapp ausgestattete Node über ihr
  Limit treiben und neu starten konnte. Das Backup gibt jede Kopie jetzt sofort wieder frei und
  streamt die versiegelte Datei von der Platte zur Freigabe (SMB und NFS), sodass der Speicherbedarf
  klein und gleichmäßig bleibt.
- Behoben: **Ein unterbrochenes Backup bringt die Node nicht mehr in eine Schleife.** Wurde ein Lauf
  vor dem Ende abgebrochen, hielt der nächste Start das Backup weiter für fällig und versuchte es
  sofort erneut. Die Laufzeit wird jetzt vor dem Upload festgehalten, sodass ein unterbrochenes
  Backup auf das nächste Intervall wartet statt in einer Schleife zu wiederholen.
- Neu: **Knopf „Verbindung speichern".** Beim Anlegen einer Backup-Verbindung gibt es jetzt einen
  eigenen Speicherknopf, statt die Felder nur beim Verlassen zu sichern.

## [0.43.0] - 2026-11-19

- Neu: **Automatisches Backup auf ein Netzlaufwerk.** Eine neue Karte unter „Sicherung" legt deine
  Einrichtung regelmäßig als verschlüsselte Datei auf einer Samba- oder NFS-Freigabe ab, ganz ohne
  Mount. Oben stehen Status und Kennzahlen (letztes Backup, Intervall, Aufbewahrung), darunter
  „Jetzt sichern" und „Verbindung testen"; Ziel und Zugang verstecken sich hinter einem Aufklapper.
  Die Sicherung nutzt dasselbe Format wie der manuelle Download und wird mit deinem Backup-Passwort
  verschlüsselt, alte Stände werden auf die eingestellte Anzahl zurückgeschnitten. Im Cluster läuft
  der Zeitplan nur auf der Hauptnode. SMB (Samba) und NFS werden beide unterstützt; bei NFS ist die
  „Freigabe" der Export-Pfad, und der Zugriff läuft über die IP der Node.
- Behoben: **Eine einmal gesetzte Hauptnode bleibt gesetzt.** Bisher konnte eine unabhängige
  Einstellungsänderung auf einer anderen Node die Hauptnode-Zuweisung im Cluster wieder entfernen,
  sodass auf der Hochverfügbarkeits-Seite erneut „zur Hauptnode machen" erschien. Die Zuweisung wird
  jetzt als eigener Eintrag synchronisiert und überlebt fremde Einstellungsänderungen.
- Behoben: **Ein Tagesreport bringt die Node nicht mehr zum Absturz.** Auf speicherbegrenzten
  Containern konnte ein großer Report die Node per OOM abschießen, weil DuckDB sich am gesamten
  Host-Speicher statt am Container-Limit orientierte. DuckDB bekommt jetzt ein passendes
  Speicherlimit und einen Platz zum Auslagern, sodass auch große Reports durchlaufen.

## [0.42.2] - 2026-11-18

- Behoben: **Protokoll- und Geräte-Seite öffnen schneller.** Auf Instanzen mit großen Blocklisten
  konnte das Öffnen von „Protokoll" oder der Geräte-Seite mehrere Sekunden dauern, weil für den
  Geräte-Filter zuerst jede Blockliste komplett im Speicher aufgebaut wurde. Jetzt werden nur noch
  die benötigten Listennamen für den Filter gelesen, sodass die Seiten wieder zügig laden. An den
  Seiten selbst ändert sich nichts.

## [0.42.1] - 2026-11-18

- Behoben: **Die Statuszeile der Übersicht zeigt den Pausen-Zustand.** Solange zum Troubleshooten
  alle Blockierung pausiert ist, steht oben jetzt „Schutz pausiert" in Warnfarbe statt des grünen
  „Schutz aktiv", sodass die Zeile der Pause-Karte darunter nicht mehr widerspricht. Die Zeile folgt
  auch einer Pause, die in einem anderen Tab oder auf einer anderen Node gesetzt wurde.

## [0.42.0] - 2026-11-18

- Neu: **Zum Troubleshooten alle Blockierung pausieren.** Eine neue Karte auf der Übersicht schaltet
  für Administratoren jede Blockierung auf einmal ab (Blocklisten, Phishing und NRD-Erkennung,
  CNAME-Uncloaking), wahlweise für eine Minute, fünf Minuten oder eine eigene Dauer in Stunden.
  Während sie läuft, zeigt die Karte einen Ring-Countdown und einen Fortsetzen-Knopf, sodass ein
  Name, den eine Liste sperren würde, normal auflöst, während du einen Fehlalarm suchst. Die Pause
  läuft von selbst aus und ein Neustart setzt sie zurück, damit der Schutz nie versehentlich aus
  bleibt.
- Geändert: **Die Hochverfügbarkeits-Seite zeigt den Cluster als Knotenkarten.** Die gepaarte Ansicht
  ordnet die Nodes jetzt als responsives Kartenraster an, mit den Cluster-Aktionen in einer
  Kopfleiste und dem Hauptknoten farblich hervorgehoben, statt einer einzelnen langen Liste. Alles,
  was die Ansicht vorher konnte, bleibt erhalten.

## [0.41.0] - 2026-11-18

- Geändert: **Das Cluster-Update auf der System-Seite zeigt den Fortschritt jeder Node.** Während ein
  Rolling-Update läuft, zeichnet „System & Diagnose" jetzt einen Gesamt-Fortschrittsbalken mit
  Prozentanzeige und je Node eine Kachel mit eigenem Ring, sodass du auf einen Blick siehst, welche
  Node gerade aktualisiert, neu startet oder schon wieder auf der neuen Version läuft. Eine
  fehlgeschlagene Node zählt nicht mehr in den Gesamtprozentsatz.
- Neu: **Ein Hinweis, während des Rollouts nichts umzustellen.** Ein Cluster-Update öffnet jetzt
  zuerst eine Warnung, und ein stehender Hinweis bleibt auf der Karte, solange das Update läuft, weil
  die Nodes nacheinander neu starten und Einstellungen, die man dazwischen ändert, verloren gehen
  können.

## [0.40.1] - 2026-11-18

- Behoben: **Die NRD-Schalter auf der Phishing-Seite reagieren sofort.** Eine NRD-Liste an- oder
  auszuschalten kippt den Schalter jetzt sofort und lädt die große Liste im Hintergrund, statt das
  Bedienelement bis zum Ende des Downloads zu blockieren. Der Server baut die Liste zudem außerhalb
  des Request-Threads neu auf, sodass die Seite flüssig bleibt.
- Geändert: **Die NRD-Beschreibungen nennen jetzt Fenster und Größe.** Jede der vier Listen gibt an,
  welche 7 Tage sie abdeckt und wie groß sie ungefähr ist; die 7-Tage-Liste ist als empfohlene
  Startwahl markiert.

## [0.40.0] - 2026-11-18

- Geändert: **Der Phishing-Filter im Protokoll öffnet jetzt ein eigenes Menü.** Seine Auswahlliste
  (jeder Treffer, nur gewarnt, nur blockiert) ist passend zur dunklen Oberfläche gestaltet, mit
  einem farbigen Punkt je Modus und einem Haken bei der aktiven Auswahl, statt des schlichten
  System-Dropdowns des Browsers. Es öffnet weiterhin per Klick oder Pfeiltaste und liest sich für
  einen Screenreader gleich.
- Geändert: **Abhängigkeiten auf den aktuellen Stand gebracht.** Alle Rust- und Web-Abhängigkeiten
  sind auf ihre neueste Version gewechselt, darunter mehrere große Versionssprünge: Rust-seitig
  argon2, totp-rs, rcgen, ureq, axum-extra, base64 und x509-parser; Web-seitig React, TypeScript,
  Vite und @vitejs/plugin-react. Am Verhalten der App ändert sich nichts; sie baut, und alle Tests
  laufen mit den neuen Versionen.

## [0.39.0] - 2026-11-17

- Geändert: **Das Protokoll ist als Fokus-Stream neu gestaltet.** Statt der Filterschiene links
  liegt die Suche oben, darunter eine ruhige Leiste mit Quell-Umschaltern und dem Phishing-Filter;
  die selteneren Filter (Typ, Antwortcode, Resolver, Gerät, Land/Netz, Zeitraum) liegen hinter
  „Mehr Filter". Jede Zeile führt die Domain groß, mit einem farbigen Punkt für die Quelle am Anfang
  und Markierungen nur dort, wo es etwas zu zeigen gibt. Alles, was die Ansicht vorher konnte, bleibt.
- Neu: **Nach Phishing filtern.** Ein neuer Filter zeigt nur Einträge, bei denen die
  Phishing-Erkennung angeschlagen hat, wahlweise nur gewarnte oder nur blockierte, quer durch die
  ganze gespeicherte Historie. So findest du eine Nachahmer-Domain gezielt, auch wenn sie längst aus
  dem Live-Strom gelaufen ist.
- Geändert: **Die Gruppenüberschriften in den Einstellungen sind deutlicher.** „Allgemein" und „DNS"
  stehen jetzt heller, kräftiger und mit einer feinen Trennlinie über ihren Zeilen, sodass die
  Leiste auf einen Blick in ihre Abschnitte zerfällt.

## [0.38.1] - 2026-11-17

- Behoben: **Der Wechsel der Einstellungs-Kategorie verschiebt die Seite nicht mehr seitlich.** Das
  Fenster reserviert nun immer Platz für die vertikale Scrollleiste, sodass eine höhere oder
  kürzere Kategorie die Leiste nicht mehr erscheinen und verschwinden lässt und das Layout nach
  links und rechts ruckt.

## [0.38.0] - 2026-11-17

- Geändert: **Die Seitenleiste ist gruppiert und leichter zu überblicken.** Das Menü ist jetzt in
  vier beschriftete Abschnitte geteilt (Überblick, Schutz, Regeln, System), jeder mit einer ruhigen
  Überschrift über seinen Seiten, und alle Einträge sind auf einen Blick sichtbar. Die beiden langen
  Abschnitte klappen nicht mehr auf und zu, sodass jede Seite einen Klick entfernt bleibt und die
  ganze Liste lesbar ist.
- Geändert: **Das Untermenü Block/Allow ist aufgeräumter.** Seine beiden Unterseiten („Eigene Listen
  per URL" und „Fertige Listen") haben nun eigene kleine Symbole und richten sich an einer
  Führungslinie aus, sodass das Untermenü als klarer Zweig der Liste lesbar ist.
- Geändert: **Die Einstellungen sind neu aufgebaut.** Die Kategorie-Leiste ist jetzt nach Allgemein
  und DNS gruppiert, mit einem Suchfeld, das eine Kategorie über den Namen oder ihren Inhalt findet
  (die Eingabe „ipv6" führt zu Netzwerk). Jede Einstellung ist eine Zeile (Name und Bedienelement);
  die Erklärung wandert hinter das ⓘ neben dem Namen. Der Expertenmodus ist nun ein ruhiger Schalter
  am Fuß der Leiste statt einer breiten Leiste oben.

## [0.37.3] - 2026-11-17

- Geändert: **Die Phishing-Markierung im Protokoll ist übersichtlicher.** Ein Treffer zeigt jetzt
  eine kleine „Phishing"-Pille in der Statusspalte neben der Quelle (Amber bei Warnen, Rot bei
  Blockieren) statt einer breiten „Gewarnt"-Leiste, sodass die Zeile ruhig bleibt. Die Art des
  Treffers und die nachgeahmte Marke stehen im aufgeklappten Detail der Zeile und im Tooltip.
- Geändert: **Klarere Phishing-Meldungen.** Der Webhook meldet nun „Phishing-Warnung" oder
  „Phishing blockiert", nennt das anfragende Gerät und sagt, ob die Antwort nur markiert oder
  blockiert wurde.
- Behoben: **Phishing-Meldungen wiederholen sich nicht mehr für eine offene Seite.** Meldungen
  werden pro Gerät und registrierbarer Domain zusammengefasst, sodass eine Seite, die viele
  Sub-Hosts derselben Domain auflöst, eine Meldung pro Stunde auslöst statt eine je Sub-Host.
- Behoben: **Die Suche im Protokoll liest jetzt das volle Aufbewahrungsfenster.** Eine Textsuche
  durchsuchte bisher nur den flüchtigen Live-Puffer, sodass ein Eintrag nach wenigen Minuten
  verschwunden schien; sie liest nun die dauerhafte Historie (gemäß eingestellter Aufbewahrung,
  z. B. 7 Tage), genau wie die Filter in der Seitenleiste.

## [0.37.2] - 2026-11-17

- Behoben: **Eine vom Client abgebrochene TCP-Verbindung wird nicht mehr als Fehler geloggt.** Wenn
  ein Client eine DNS-über-TCP-Verbindung einfach schloss (Reset durch Gegenstelle), während
  JustDNS auf die nächste Nachricht wartete, erschien eine irritierende `WARN` über eine mit Fehler
  beendete Verbindung. Das gilt nun als der saubere Abschluss, der es ist, sodass normale
  Client-Trennungen im Protokoll ruhig bleiben.

## [0.37.1] - 2026-11-17

- Behoben: **Listen für neu registrierte Domains (NRD) wirken jetzt direkt nach dem Einschalten.**
  Bisher wurde ein frisch aktivierter NRD-Feed nur registriert und erst beim nächsten
  Hintergrund-Refresh bis zu zwölf Stunden später geladen — bis dahin wurden verdächtige frische
  Domains weder im Protokoll markiert noch gemeldet. Das Einschalten eines Feeds (oder Presets)
  lädt ihn nun sofort im Hintergrund, und das Download-Zeitlimit wurde erhöht, damit die größeren
  Fenster genug Zeit zum Abschließen haben.

## [0.37.0] - 2026-11-17

- Neu: **Phishing-Schutz gegen Nachahmer- und frische Domains.** Blocklisten greifen nur, wenn
  ein Name schon auf ihnen steht — gegen gezieltes Phishing über frisch registrierte
  Nachahmer-Domains hilft das kaum. JustDNS prüft Anfragen jetzt zusätzlich **berechnet**: auf
  verwechselbare Zeichen und Punycode gegen eine Liste geschützter Marken (Tech & Mail, Banken AT
  und DE, dazu eigene) und, über ein Listen-Abo, auf **neu registrierte Domains** (NRD). Pro
  Kategorie entscheidest du zwischen **nur warnen** (die Antwort bleibt unverändert, der Treffer
  wird nur im Protokoll markiert und optional per Webhook gemeldet) und **blockieren**. Die
  Erkennung läuft vollständig lokal; die NRD-Feeds (Quelle HaGeZi, GPLv3) sind als Zeitfenster
  einzeln anklickbar — vom kleinsten 7-Tage-Fenster bis 28 Tage. Neuer Menüpunkt *Phishing-Schutz*
  unter DNSSEC; Treffer erscheinen als Badge im Protokoll. Standardmäßig aus, Änderungen wirken
  sofort ohne Neustart. (Eine optionale Online-Prüfung des Registrierungsdatums per RDAP ist
  vorbereitet, aber noch nicht im Dashboard freigeschaltet.)

## [0.36.0] - 2026-11-15

- Neu: **CNAME-getarnte Tracker entlarven.** Manche Tracker verstecken sich als CNAME auf einer
  scheinbar eigenen Subdomain (z. B. `metrics.shop.de`, das auf einen Tracker verweist), sodass
  der angefragte Name auf keiner Liste steht und durchrutscht. JustDNS prüft jetzt die CNAME-Ziele
  in der Antwort gegen deine Sperrlisten und blockt die Anfrage, wenn ein Ziel ein bekannter
  Tracker ist, auch wenn der angefragte Name selbst erlaubt wäre. Standardmäßig an; ein neuer
  Schalter unter Filterung schaltet es aus. Es prüft nur die Records, die eine Antwort ohnehin
  mitbringt, kostet also keine zusätzliche Auflösung.

## [0.35.0] - 2026-11-15

- Neu: **Eine Sperrliste gegen den eigenen Verlauf testen, bevor man sie einschaltet.** Jedes
  Katalog-Preset und jede eigene Block-Liste per URL hat jetzt einen *Testen*-Knopf, der die Liste
  gegen deinen aufgezeichneten Verlauf der letzten 24 Stunden oder 7 Tage rechnet, ohne etwas zu
  aktivieren. Er zeigt, wie viele Anfragen die Liste zusätzlich blocken würde, aufgeschlüsselt nach
  Gerät und Domain, und markiert ausdrücklich freigegebene Namen, die sie treffen würde. So siehst
  du Wirkung und Kollateral, bevor du dich für eine Liste entscheidest.

## [0.34.6] - 2026-11-15

- Geändert: **Der Listen-Katalog führt jetzt mit den empfohlenen Listen, gold umrandet.**
  Empfohlene Listen stehen oben im Katalog (die JustDNS-Liste zuerst) und tragen einen goldenen
  Rand, damit die sinnvollen Startwahlen sofort ins Auge fallen. Die JustDNS-Ergänzung heißt jetzt
  *JustDNS DACH* statt *JustDNS DACH-Ergänzung*.

## [0.34.5] - 2026-11-15

- Behoben: **In Dialogen bleibt der Fokus beim Tippen jetzt im Feld.** Dialoge wie
  *Benutzer anlegen* und der Zertifikate-Dialog setzten den Fokus nach jedem Zeichen zurück,
  sodass man nur einen Buchstaben tippen konnte, bevor der Cursor aus dem Feld sprang. Die
  Fokus-Logik des Dialogs läuft jetzt einmal beim Öffnen statt bei jedem Render, ein Feld bleibt
  also beim Tippen fokussiert.

## [0.34.2] - 2026-11-15

- Sicherheit: **Die Cluster-Peer-API drosselt jetzt falsche Sync-Keys.** Der Peer-Snapshot –
  der jeden Passwort-Hash und jedes TOTP-Secret enthält – war allein durch den geteilten
  Sync-Key gesperrt, ohne Begrenzung beim Raten. Fehlgeschlagene Peer-Auth-Versuche werden jetzt
  gedrosselt (ein gültiger Key wird immer zuerst geprüft, echte Nodes also nie blockiert), sodass
  der Key nicht mehr in Linienrate gegen den Endpunkt brute-forcebar ist.

## [0.34.1] - 2026-11-15

- Behoben: **Das rollende Cluster-Update lädt die Wiederherstellungsdatei jetzt zuverlässig
  herunter.** Der automatische Backup-Download wurde im selben Moment aufgeräumt, in dem er
  ausgelöst wurde – das konnte ihn abbrechen, bevor der Browser mit dem Speichern begann. Ein
  Update des ganzen Clusters ließ den Admin so oft ohne die versprochene Datei zurück. Das
  Aufräumen passiert jetzt verzögert, und ein wirklich fehlgeschlagener Download wird klar
  angezeigt statt still verschluckt – das Update läuft weiter, da jede Node ihr eigenes
  On-Disk-Safety-Backup schreibt, der Rollback bleibt also abgesichert.

## [0.34.0] - 2026-11-15

- Neu: **Eine JustDNS-DACH-Blockliste im Katalog, mit „Empfohlen"-Badge.** Der Block/Allow-Katalog
  bietet jetzt eine selbst gepflegte Ergänzung für deutschsprachige Reichweitenmessung
  (INFOnline/IVW, VG Wort METIS, ÖWA), die internationale Listen schwächer abdecken — ein kleines,
  einzeln geprüftes Delta, gedacht als Zusatz zu *Hagezi Normal*, nicht als Ersatz. Jede Domain
  ist ein reines Mess-Beacon ohne Seitenfunktion, Fehlalarme also nahezu null, daher trägt sie den
  grünen **Empfohlen**-Badge in der Kategorie Werbung & Tracker. Die Einträge kommen aus dem öffentlichen
  Repository [justdns-dach-blocklist](https://github.com/bonderaustriaAT/justdns-dach-blocklist).

## [0.33.0] - 2026-11-15

- Neu: **Ein „Empfohlen"-Badge im Listen-Katalog.** Der Block/Allow-Katalog markiert jetzt die
  sinnvollen Standardwahlen mit einem grünen **Empfohlen**-Badge, damit man ohne Abwägen jedes
  Eintrags gegen sein Fehlalarm-Risiko schnell eine gute Startliste aktivieren kann. Vorerst
  tragen es *Hagezi Normal* (Werbung und Tracker) und *Hagezi Threat Intelligence* (Sicherheit).

## [0.32.1] - 2026-11-14

- Geändert: **Das Privatsphäre-Dashboard führt schneller zur Weltkarte.** Die Listen
  „Meistkontaktierte Firmen" und „Geräte" zeigen jetzt standardmäßig die obersten fünf, jeweils
  mit „Mehr anzeigen" zum Ausklappen – so ist die Weltkarte darunter ohne langes Scrollen zu
  sehen.

## [0.32.0] - 2026-11-14

- Neu: **Weltkarte, wohin die Geräte telefonieren – und beobachtete Netze.** Der Abschnitt
  „Wohin telefonieren deine Geräte" im Privatsphäre-Dashboard beginnt jetzt mit einer offline
  eingebetteten Weltkarte, die jedes Land nach Kontaktvolumen einfärbt; ein Klick auf ein Land
  filtert die Netz-Liste darauf. Du kannst ein Land oder Netz (ASN) als **beobachtet**
  markieren – global über die Karte oder pro Gerät und Gruppe in deren Richtlinie – und JustDNS
  hebt dann jede passende Antwort im Protokoll mit einem bernsteinfarbenen Abzeichen hervor und
  kann bei Kontakt einen Webhook-Alarm senden (standardmäßig aus). Beobachten ist rein ein
  Lese-Marker: es markiert und alarmiert, blockt aber nichts und berührt den DNS-Hotpath nicht.
  Die Karte ist ein gebündeltes, offline eingebettetes SVG (Simple World Map von Al MacDonald
  und Fritz Lekschas, CC BY-SA 3.0) – keine Map-Bibliothek, keine Netzwerkaufrufe.

## [0.31.0] - 2026-11-14

- Geändert: **Cluster-Update einfacher und sicherer.** Das Aktualisieren des ganzen Clusters
  ist jetzt leichter erreichbar und schwerer falsch zu machen. Auf dem Hauptknoten heißt der
  Update-Button unter **System & Diagnose** jetzt **Cluster aktualisieren** und startet den
  rollenden Update direkt dort (ein Follower verweist stattdessen auf den Hauptknoten); vorab
  wird kurz geprüft, ob überhaupt ein Update vorliegt, damit nicht unnötig nach einem
  Backup-Passwort gefragt wird. Das Backup-Passwort wird zweimal eingegeben, um einen Vertipper
  in einem nicht wiederherstellbaren Passwort zu erkennen, und ein Fehler, bei dem dieses Feld
  nach einem Zeichen den Fokus verlor, ist behoben.

## [0.30.0] - 2026-11-14

- Neu: **Land und Netz hinter jeder Antwort sehen (GeoIP).** JustDNS ordnet jetzt jede
  Adresse, zu der ein Name auflöst, ihrem **Land** und **Netz (ASN)** zu – so erkennst du auf
  einen Blick, dass ein Gerät gerade einen Namen in ein Netz in einem anderen Land aufgelöst
  hat. Das Protokoll zeigt neben den aufgelösten Adressen eine Flagge und den Netzbetreiber,
  der Live-Feed lässt sich auf ein Land oder einen ASN einschränken, und die
  Privatsphäre-Seite bekommt einen Abschnitt **Wohin telefonieren deine Geräte**, der die
  Ziele des ganzen Netzwerks nach Land und Netz gruppiert. Es läuft **ausschließlich offline**
  – eine lokale Datenbankdatei, nie eine Online-Abfrage – und ist mit den DB-IP-Lite-Daten
  sofort einsatzbereit; mit eigenen MaxMind-GeoLite2-Dateien austauschbar oder ganz
  abschaltbar. Am DNS-Dienst und am Protokoll ändert sich nichts; die Zuordnung passiert beim
  Lesen des Dashboards. Siehe [den Leitfaden](docs/guides/geoip.de.md).

## [0.29.1] - 2026-11-14

- Geändert: **Der Nur-Lesen-Hinweis auf einer Follower-Node ist jetzt unübersehbar.** Auf einer
  von einer Hauptnode verwalteten Node läuft der Hinweis, der auf die Hauptnode zeigt, jetzt als
  gelber Streifen über die volle Breite ganz oben auf jeder Seite – über Sidebar und Inhalt, mit
  Schloss-Icon und Link zur Hauptnode – statt als dezente Zeile im Inhalt.

## [0.29.0] - 2026-11-14

- Neu: **Den ganzen Cluster von einer Node aus verwalten.** Du kannst jetzt eine
  **Hauptnode** festlegen und dort alles verwalten – jede andere Node wird zur
  nur-lesenden Follower-Node, die nur anwendet, was die Hauptnode synchronisiert. Das
  Dashboard einer Follower-Node öffnet sich weiterhin (zum Einloggen und Nachsehen beim
  Debuggen), zeigt einen Hinweis mit der Adresse der Hauptnode und weist Änderungen ab.
  Auf der HA-Seite der Hauptnode setzt du zusätzlich die Node-eigenen Felder, die nie
  synchronisiert werden – Anzeigename, DoT/DoH-Hostname, Zertifikatswahl und
  Block-Page-Adresse – und löst auf jeder Node ein Update aus, ohne dich je dort
  einzuloggen. Du kannst von der Hauptnode aus auch den **ganzen Cluster der Reihe nach
  aktualisieren**: jeder Follower wird einzeln aktualisiert und erst weitergeschaltet, wenn
  er wieder läuft und die neue Version ausliefert, danach aktualisiert sich die Hauptnode
  zuletzt selbst – kommt eine Node nicht rechtzeitig zurück, stoppt der Vorgang und die
  Hauptnode bleibt unangetastet. Fällt die Hauptnode aus, kann jede Node auf ihrer eigenen
  HA-Seite die Rolle übernehmen. Standardmäßig aus: ohne gewählte Hauptnode bleibt jede Node
  beschreibbar wie bisher. Siehe [den Leitfaden](docs/guides/high-availability.de.md).

## [0.28.0] - 2026-11-14

- Neu: **Security-Header zur Browser-Härtung.** Jede Dashboard-Antwort trägt jetzt eine
  strenge Content-Security-Policy plus Clickjacking-Schutz (`X-Frame-Options`,
  `frame-ancestors`), No-Sniff, eine `no-referrer`-Policy und eine abgeriegelte
  Permissions-Policy. Der Browser führt nur noch Skripte aus und lädt nur Ressourcen, die
  von JustDNS selbst kommen, und weigert sich, das Dashboard im Rahmen einer fremden Seite
  darzustellen. Standardmäßig an, nichts einzurichten. (Noch kein HSTS – das wartet auf das
  Ausliefern des Dashboards über HTTPS per Default.) Siehe
  [den Leitfaden](docs/guides/browser-hardening.de.md).

## [0.27.0] - 2026-11-14

- Neu: **Eine Firma nur für ein einzelnes Gerät aus dem Privatsphäre-Dashboard blocken.**
  Öffne ein Gerät (tippe es in der Liste „Nach Gerät" an) – jede Firmenzeile trägt jetzt
  einen **Für dieses Gerät**-Knopf (für Editor und Admin). Er blockt die Firma – alle
  Domains, die der Katalog zu ihr kennt – nur für dieses eine Gerät, indem er sie der
  eigenen Geräte-Richtlinie hinzufügt; der Rest des Netzwerks bleibt unberührt. Wie der
  netzwerkweite Block ist er idempotent, und das Ergebnis sagt, wie viele Einträge neu
  waren. Der **Blocken**-Knopf in der Firmenansicht blockt weiterhin netzwerkweit – jetzt
  kannst du die Reichweite wählen.

## [0.26.1] - 2026-11-14

- Behoben: **Firmen- und Gerätenamen im Privatsphäre-Dashboard sind voll lesbar.** Lange
  Namen wurden abgeschnitten, obwohl Platz da war. Die Firmenliste und die Firmenansicht
  geben der Namensspalte jetzt genug Breite, und lange Gerätenamen brechen auf eine zweite
  Zeile um, statt abgeschnitten zu werden.

## [0.26.0] - 2026-11-14

- Neu: **Eine Firma direkt aus dem Privatsphäre-Dashboard blocken.** Ein Klick auf eine Firma
  zeigt jetzt einen **Blocken**-Knopf (für Editor und Admin). *Firma blocken* fügt alle
  Domains, die der Katalog zu dieser Firma kennt, zu deiner Blockliste hinzu – nicht nur die
  bisher gesehenen – damit sie ab der nächsten Anfrage überall geblockt ist; jede Domain-Zeile
  hat zusätzlich einen eigenen Blocken-Knopf für einen einzelnen Namen. Das Blocken ist
  idempotent (noch einmal gedrückt kommt nichts dazu, und das Ergebnis sagt, wie viele Einträge
  neu waren), und die Einträge landen in deiner eigenen Blockliste, markiert mit dem Firmennamen
  – prüfen oder rückgängig machen kannst du sie auf der Seite Sperr- & Erlauben-Listen. Damit
  wird aus „mit wem redet dieses Gerät?" ein Klick zum Handeln.

## [0.25.1] - 2026-11-14

- Geändert: **Feinschliff am Privatsphäre-Dashboard.** Ein Klick auf eine Firma öffnet
  jetzt eine eigene Ansicht mit **welchen Geräten** sie kontaktiert haben und **welchen
  genauen Domains** dahinter aufgelöst wurden (etwa `graph.facebook.com`,
  `connect.facebook.net`), je mit geblocktem Anteil. Die Zahl „Durchgekommen" ist jetzt
  rot, damit sie als die Zahl zum Hinschauen liest, die Geräte-Karten heben sich besser
  von der Karte dahinter ab, und die einzeilige Schlagzeile ist entfallen.

## [0.25.0] - 2026-11-12

- Neu: **Privatsphäre-Dashboard.** Eine neue Seite **Privatsphäre** (in der Seitenleiste,
  neben Übersicht und Protokoll) ordnet die DNS-Anfragen deiner Geräte den **Firmen** hinter
  den Namen zu – statt einer Domain-Liste siehst du in einfacher Sprache, dass ein Handy
  heute 240× Google kontaktiert hat oder ein TV ständig mit einer Analyse-Firma redet.
  Gezeigt werden netzwerkweite Summen (Tracker-Kontakte, wie viele geblockt, wie viele
  durchgekommen sind), die meistkontaktierten Firmen mit einer Farbe je Kategorie und einem
  Balken für den geblockten Anteil sowie eine Aufschlüsselung je Gerät, in die du
  hineintippen kannst, um genau zu sehen, mit welchen Firmen ein Gerät redet. Wählbar sind
  24 Stunden, 7 Tage oder 30 Tage. Der Firmenkatalog ist kuratiert und in JustDNS
  einkompiliert – er deckt die großen Werbe-, Analyse-, Social- und Fingerprinting-Netzwerke
  ab, holt keinen Feed und funkt nichts nach Hause. Für jeden angemeldeten Benutzer lesbar;
  node-lokal wie die übrigen Statistiken.

## [0.24.1] - 2026-11-11

- Neu: **Prometheus-Metrics-Token im Dashboard.** Der Scrape-Endpunkt `GET /metrics`
  braucht zum Einschalten keine Umgebungsvariable mehr. Unter _Einstellungen → Netzwerk_
  gibt es jetzt ein Feld **Metrics-Token (Prometheus)**: Token mit einem Klick generieren,
  in deine Prometheus-scrape_config kopieren, und der Endpunkt ist an; Feld leeren schaltet
  ihn aus. Das Token liegt bei den übrigen Einstellungen, verschlüsselt im Ruhezustand, und
  wird für Nicht-Admins ausgeblendet. Die alte Umgebungsvariable `JUSTDNS_METRICS_TOKEN`
  funktioniert weiterhin und greift als Fallback, solange im Dashboard kein Token gesetzt
  ist — bestehende Installationen sind also nicht betroffen.
- Geändert: **Aufgeräumtes Backup-Passwortfeld.** Die Verschlüsselungspasswort-Felder beim
  Backup-Download sitzen jetzt in einer beschrifteten, breitenbegrenzten Gruppe mit kleinem
  Schloss-Icon und kürzerem Hilfetext, statt sich über die ganze Zeile zu ziehen.

## [0.24.0] - 2026-11-10

- Neu: **Verschlüsselung im Ruhezustand.** Die Dateien mit JustDNS' Geheimnissen — die
  Kontenliste (Passwort-Hashes, TOTP-Secrets, Wiederherstellungscodes) und die geheimen
  Teile deiner Einstellungen (Benachrichtigungs-Webhook oder Bot-Token) — liegen jetzt
  **verschlüsselt auf der Platte**, sodass eine kopierte Daten-Partition, ein Backup oder
  ein VM-Snapshot ohne den Schlüssel wertlos ist. Es ist vollautomatisch: Es gibt nichts
  einzuschalten, und eine bestehende Installation rüstet sich beim ersten Start selbst um
  (sie liest die alten Klartext-Dateien und schreibt sie versiegelt zurück). Der Schlüssel
  ist ein Zufallswert, beim ersten Start erzeugt und in einem **eigenen Volume** (`/keys`)
  gehalten, getrennt von den Daten, damit ein geklautes Daten-Volume ihn nicht
  mitentschlüsselt; die offizielle `docker compose`-Installation legt dieses Volume
  automatisch an. Jede Datei wird mit ChaCha20-Poly1305 unter einem je Datei aus dem
  Masterschlüssel abgeleiteten (HKDF-SHA256) Teilschlüssel versiegelt, und das Laden ist
  fail-closed — ein fehlender oder falscher Schlüssel stoppt den Knoten mit einem klaren
  Fehler, statt still ohne Konten zu starten. Das schützt Daten im Ruhezustand, nicht
  einen voll kompromittierten laufenden Host (der bewusste Preis dafür, ohne Passwort beim
  Start auszukommen). Neuer Guide: _Verschlüsselung im Ruhezustand_ (DE + EN). **Sichere
  das Schlüssel-Volume getrennt — bei Verlust sind die versiegelten Dateien unlesbar.**
- Neu: **Passwortverschlüsselte Sicherungen.** Eine Konfigurationssicherung ist keine
  Klartextdatei mehr. Beim Herunterladen legst du jetzt ein **Verschlüsselungspasswort**
  fest (zweimal eingegeben), und die Datei wird damit versiegelt — Argon2id, um das
  Passwort zu strecken, ChaCha20-Poly1305 zum Verschlüsseln — sodass eine Sicherung, die
  weiterhin Einstellungen wie Resolver-Adressen oder eine Webhook-URL enthält, nie im
  Klartext lesbar ist. Dasselbe Passwort schützt die Sicherung, die das Ein-Klick-**Update**
  vor dem Start anlegt, sodass auch die Vor-Update-Kopie auf der Platte versiegelt ist. Die
  Wiederherstellung fragt nach dem Passwort und meldet ein falsches klar; ältere
  unverschlüsselte Sicherungen lassen sich weiterhin zurückspielen (Passwort leer lassen).
  **Behalte das Passwort — es gibt keine Wiederherstellung, und ohne es lässt sich eine
  Sicherung nicht zurückspielen.**

## [0.23.0] - 2026-11-08

- Neu: **Benachrichtigungen & Alerts.** JustDNS kann sich jetzt über einen **Webhook** bei
  dir melden, wenn im Cluster etwas Aufmerksamkeit braucht, statt darauf zu warten, dass du
  es im Dashboard bemerkst. Wähle ein Format — generisch/ntfy, Slack, Discord oder
  Telegram — und schalte beliebige der vier Ereignisse ein: eine **Node fällt aus** (und
  kommt zurück), eine neue **Version verfügbar**, ein **Zertifikat läuft bald ab** und ein
  **Gerät wird ungewöhnlich oft geblockt** im Zeitfenster (klassisches Malware-Beacon-
  Zeichen; standardmäßig aus, mit einstellbarer Schwelle und Fenster). Jede Node sendet ihre
  eigenen Alerts, mit dem Instanznamen als Präfix; den clusterweit identischen
  „Update verfügbar“-Alert sendet nur eine Node, damit du ihn nicht doppelt bekommst.
  Konfiguriert als neuer Abschnitt **Einstellungen → Benachrichtigungen**, mit einem Knopf
  **Test senden**, der eine einzelne Nachricht verschickt, damit du den Kanal prüfen kannst.
  Webhook-URL und Telegram-Token werden wie die übrige Konfiguration gespeichert und im UI
  maskiert. Neuer Leitfaden: _Benachrichtigungen & Alerts_ (DE + EN).

## [0.22.2] - 2026-11-08

- Behoben: **Der Schalter „Anfrage-Protokoll" wirkt jetzt wirklich.** Der Umschalter unter
  Einstellungen wurde angezeigt und gespeichert, aber nie ausgewertet — Anfragen wurden
  immer aufgezeichnet. Jetzt ist es ein echter Schalter an der Aufzeichnung: Ausgeschaltet
  schreibt diese Node keine neuen Zeilen mehr, Live-Protokoll, Abfrage-Explorer und
  Dashboard-Statistik bekommen keine neuen Einträge (Gespeichertes bleibt bis zur
  Aufbewahrungsgrenze); wieder an, läuft die Aufzeichnung ab der nächsten Anfrage weiter —
  ohne Neustart.
- Geändert: **Das Protokoll sagt, wessen Anfragen es zeigt.** Eine kurze Notiz unter dem
  Titel stellt klar, dass die **Live**-Ansicht nur den Verkehr dieser Node zeigt, während
  das **Filtern** die volle Historie liest — die im Cluster über jede Node spannt, jede
  Zeile mit dem Abzeichen der Node, die geantwortet hat. Das klärt „warum ist die geblockte
  Anfrage meines Geräts nicht hier?", wenn das Gerät eine andere Node für DNS nutzt. Der
  Guide hat einen passenden Abschnitt bekommen.

## [0.22.1] - 2026-11-08

- Behoben: **Ein Cluster schaltet die Block-Seite nicht mehr von selbst ab.** Der
  An/Aus-Schalter der Block-Seite (samt Text, Modus und Adresse) hing bisher in dem einen
  Einstellungs-Datensatz, den die Knoten synchronisieren. Dadurch konnte eine *beliebige*
  fremde Einstellungsänderung auf einem Knoten einen älteren Stand „Block-Seite aus" auf
  den anderen tragen — die Listener kamen beim Start hoch und gingen wenige Sekunden
  später, nach dem ersten Sync, wieder aus. Die Block-Seite wird jetzt als eigener
  Datensatz mit eigenem Zeitstempel synchronisiert und ändert sich clusterweit nur noch,
  wenn du die Block-Seite wirklich änderst. Jeder Knoten behält weiter seine eigene
  Server-IP.

## [0.22.0] - 2026-11-08

- Neu: **„Seite freigeben lassen" auf der Block-Seite.** Wenn jemand auf einer gesperrten
  Seite landet, bietet die Block-Seite jetzt einen Knopf, um Zugang zu erbitten — mit
  optionaler Begründung — statt ihn nur zu stoppen. Jede Anfrage landet in der neuen
  Warteschlange unter **System → Freigaben** (nur Admin, mit Zähler-Zeichen) und zeigt,
  welches Gerät gefragt hat, wann, welche Seite und *wodurch* sie blockiert wurde (die
  passende Liste oder Kategorie). Gib die Seite fürs einzelne Gerät, die ganze Gruppe oder
  für alle frei (eine dauerhafte globale Erlaubnis, vorher bestätigt), oder lehne die
  Anfrage ab. Eine Erlaubnis gewinnt vor einer Sperre, also löst eine freigegebene Seite ab
  der nächsten Anfrage wieder normal auf. Im Cluster ist die Warteschlange geteilt, du gibst
  also einmal auf einer beliebigen Node frei. Neue Anleitung: _Freigabe-Anfragen_ (DE + EN).
- Behoben: **Eine geblockte Domain ohne brauchbare Block-Seiten-IP antwortet nicht mehr mit
  `0.0.0.0`.** Diese Antwort ließ Browser `ERR_ADDRESS_INVALID` zeigen; ist die Block-Seite
  an, aber ihre Server-IP leer oder ungültig, liefert die A-Anfrage jetzt NODATA (keine
  Adresse) — genau wie bei AAAA.
- Geändert: **Die Server-IPs der Block-Seite tragen sich selbst ein.** Schaltest du die
  Block-Seite ohne Server-IPv4/-IPv6 an, leitet JustDNS sie jetzt aus der eigenen
  Cluster-Adresse der Node ab, sodass ein geblockter Name ohne manuelles Eintippen auf die
  richtige Node zeigt (ein falscher Wert — etwa eine eingefügte URL — war die übliche Ursache
  für `ERR_ADDRESS_INVALID`).

## [0.21.7] - 2026-11-08

- Behoben: **Geblockte HTTPS-Domains erreichen hinter einem Reverse-Proxy wieder die
  Sperrseite.** Im Reverse-Proxy-Modus hörte die Node nicht mehr auf Port 443 — ein
  geblockte Seite über `https://` endete in „Verbindung abgelehnt" statt in der
  Weiterleitung, weil geblockte Domains direkt auf die Node zeigen und den Proxy umgehen.
  Die Node bedient jetzt **immer** Port 80 **und** 443, solange die Sperrseite an ist; der
  Reverse-Proxy-Schalter steuert nur noch, ob dem `X-Forwarded-Host`-Header vertraut wird.
  Die unvermeidbare Zertifikatswarnung bei einer geblockten `https://`-Domain bleibt gleich
  (sie erscheint in jedem Modus); die Landing-Seite selbst liefert der Proxy weiterhin mit
  sauberem Zertifikat.

## [0.21.6] - 2026-11-09

- Geändert: **Der Reverse-Proxy ist jetzt der empfohlene Block-Seiten-Modus**, und seine
  Anleitung ist klarer. Die Modus-Liste in den Einstellungen zeigt _Hinter eigenem
  Reverse-Proxy_ zuerst und als empfohlen. Die Anleitung nutzt eine eigene Subdomain
  (`block.justfuture.at`), stellt klar, dass der Pfad egal ist (der Proxy reicht einfach den
  ganzen Host weiter — kein `/blockpage`-Routing nötig), warnt davor, den Admin-UI-Host
  mitzubenutzen, und ergänzt einen Weg „bestehenden Host mitbenutzen" über eine NGINX-Proxy-
  Manager-Custom-Location.
- Neu: **Ein Test sichert ab, dass die Block-Seiten-Einstellungen im Cluster synchronisieren.**
  Adresse der Sperrseite, Modus, An/Aus-Schalter, Überschrift und Text werden über HA-Knoten
  geteilt; nur die knotenlokale Server-IP bleibt lokal (jeder Knoten zeigt geblockte Namen auf
  sich selbst). Das war schon so — der Test hält es ab jetzt fest.

## [0.21.5] - 2026-11-09

- Geändert: **Der Ausführlichkeits-Umschalter reagiert sofort, und der Log zeigt, dass er
  arbeitet.** Wählst du Normal / Debug / Trace, wird die gewählte Stufe jetzt sofort
  hervorgehoben, statt auf die nächste Status-Abfrage zu warten; während der Dienst sie
  übernimmt, zeigt das Diagnose-Protokoll einen kleinen Spinner und einen dünnen Ladebalken,
  damit sichtbar ist, dass etwas passiert. Schlägt die Änderung fehl, springt der Umschalter
  mit der Fehlermeldung auf die aktive Stufe zurück.
- Geändert: **Klarere Hilfe zum Reverse-Proxy-Modus.** Der Reverse-Proxy ist nur der
  TLS-Vorbau: Die JustDNS-Node liefert die Seite weiterhin selbst, der Proxy reicht an dieselbe
  Node weiter und stellt nur das Zertifikat bereit. Einstellungs-Hilfe und Block-Seiten-Guide
  sagen das jetzt deutlich — geblockte Namen zeigen weiter auf die Node (Server-IPv4), der
  Proxy sitzt nur vor dem Landing-Hostnamen.

## [0.21.4] - 2026-11-09

- Neu: **Ein neuer Block-Seiten-Modus — _Hinter eigenem Reverse-Proxy_.** Betreibst du
  schon NGINX Proxy Manager, Traefik oder einen anderen Reverse-Proxy, darf dieser HTTPS
  terminieren und per HTTP an JustDNS weiterreichen; JustDNS verwaltet dann kein eigenes
  Zertifikat mehr. Modus einschalten, die öffentliche Block-Seiten-Adresse und die IP
  dieser Box eintragen — die Einstellungsseite zeigt genau, was am Proxy einzurichten ist
  (inklusive des einen `X-Forwarded-Host`-Headers, den NGINX Proxy Manager braucht). Die
  Block-Seiten-Anleitung enthält eine Schritt-für-Schritt-NPM-Konfiguration.
- Behoben: **Die gehostete Block-Seite konnte über HTTP/2 in einer Schleife weiterleiten.**
  Eine HTTP/2-Anfrage trägt keinen `Host`-Header — der Hostname steht im `:authority`-Feld
  —, der Server las also einen leeren Host, traf nie den Landing-Host und leitete endlos
  weiter. Er liest jetzt die Authority (und hinter einem vertrauten Reverse-Proxy
  `X-Forwarded-Host`), sodass die Landing-Seite ausgeliefert wird statt zu schleifen.

## [0.21.3] - 2026-11-09

- Behoben: **Eine geblockte Seite zeigte „Website ist nicht erreichbar" statt der
  Block-Seite.** War für die Block-Seite keine IPv6 gesetzt, beantwortete JustDNS die
  AAAA-Anfrage (IPv6) einer geblockten Domain mit der Nulladresse `::`. Dual-Stack-Browser
  bevorzugen IPv6 und lehnen `::` sofort ab (`ERR_ADDRESS_INVALID`), statt auf die
  IPv4-Block-Seite auszuweichen — die Seite blieb also unsichtbar, selbst bei korrekter
  IPv4. Eine geblockte AAAA-Anfrage ohne konfigurierte Block-Seiten-IPv6 bleibt jetzt leer
  (NODATA), damit der Browser die IPv4-Block-Seite nutzt. Hinweis: Die **Server-IPv4** der
  Block-Seite muss die Adresse des JustDNS-Geräts selbst sein (dort sind die Ports 80/443
  veröffentlicht), nicht die eines anderen Hosts.

## [0.21.2] - 2026-11-09

- Behoben: **Hochgeladene Zertifikate gingen bei jedem Update verloren.** Der
  Zertifikatsspeicher lag standardmäßig außerhalb des `/data`-Volumes, sodass alles außer
  dem eingebauten selbstsignierten Zertifikat beim Neu-Erzeugen des Containers verschwand.
  Der Speicher liegt jetzt unter `/data/certs` und übersteht Updates und Neustarts. Nach dem
  Update die Zertifikate einmalig neu anlegen — danach bleiben sie erhalten.

## [0.21.1] - 2026-11-09

- Behoben: **Das v0.21.0-Image ließ sich nicht bauen** — ein verirrtes Anführungszeichen
  in den deutschen UI-Texten brach die Typprüfung. Diese Version baut und veröffentlicht
  sauber.
- Geändert: **Die Block-Seiten-Ports werden beim Update jetzt automatisch veröffentlicht.**
  Der Updater-Sidecar stellt die Ports 80/443 sicher — über eine kleine, klar
  gekennzeichnete Compose-Override — sodass die Sperrseite nach einem Update erreichbar ist,
  ohne am Host etwas zu ändern. Eine Installation mit dem alten Updater vor 0.21.1 muss den
  Sidecar einmalig auffrischen; siehe Block-Seiten-Guide.

## [0.21.0] - 2026-11-09

- Geändert: **Die Block-Seite ist viel einfacher einzurichten — und sie lädt jetzt
  wirklich.** Die Einstellungen beginnen nun mit einem **Modus**-Schalter: *Auf eigener
  Domain hosten (empfohlen)* oder *Direkt auf dieser Box anzeigen*. Im Hosted-Modus leitet
  JustDNS eine geblockte Domain auf deinen eigenen Hostnamen weiter — z. B.
  `https://justdns.justfuture.at/blockpage` — mit der geblockten Domain als `?d=` angehängt,
  und liefert die Seite dort mit einem für deinen Namen gültigen Zertifikat aus. So lädt sie
  über HTTPS **ohne Warnung** und kann anzeigen, welche Domain gesperrt wurde. Hinweise im
  Formular erklären die einmaligen Rewrite- und Zertifikats-Schritte.
- Behoben: **„Verbindung abgelehnt", wenn die Block-Seite an war.** Das offizielle
  Docker-Compose veröffentlicht jetzt die Ports **80** und **443**, sodass eine geblockte
  Domain die Seite tatsächlich erreicht statt einer abgelehnten Verbindung. Auf deinem Host
  die zwei Port-Zeilen einmalig nachtragen und den Dienst neu erzeugen — oder den Resolver
  mit `network_mode: host` betreiben.

## [0.20.0] - 2026-11-09

- Neu: **Zertifikate werden jetzt über einen Hochverfügbarkeits-Cluster
  synchronisiert.** Der ganze Zertifikatsspeicher — inklusive privater Schlüssel —
  reist über den authentifizierten Abgleich zwischen deinen Knoten, sodass ein
  Zertifikat, das du auf einem Knoten anlegst, hochlädst oder erneuerst, auf allen
  vorhanden ist und eine Speicher-Id überall dasselbe Zertifikat meint. Die
  Zertifikatsauswahl der Block-Seite wird mitgeteilt; die DoT/DoH-Auswahl und die
  Block-Seiten-Server-IP bleiben knotenlokal (jeder Knoten bedient seinen eigenen
  Hostnamen und zeigt geblockte Namen auf sich selbst). Schlüssel verlassen den Cluster
  nie.

## [0.19.1] - 2026-11-09

- Neu: **Die Block-Seite kann weiterleiten, statt selbst auszuliefern.** Trage unter
  **Einstellungen → Block-Seite** eine **Weiterleitungs-URL** ein, und JustDNS beantwortet
  geblockte Anfragen mit einem HTTP 302 dorthin — so hostest du die Erklärseite unter
  einem echten Hostnamen mit gültigem Zertifikat (per DNS-Rewrite auf JustDNS oder hinter
  einem Reverse-Proxy) und musst hier gar kein Zertifikat verwalten.
- Geändert: **Neues Aussehen der Block-Seite.** Die ausgelieferte Seite ist aufgeräumter —
  ein ruhiges dunkles Layout mit pulsierendem Status-Punkt, dem geblockten Host als
  Mono-Chip und einer Zeile „geschützt durch JustDNS".
- Behoben: **Lange Sidebar-Einträge werden nicht mehr abgeschnitten.** Namen wie
  „System & Diagnose" und „Hochverfügbarkeit" brechen jetzt um, statt mit „…" gekürzt zu
  werden.

## [0.19.0] - 2026-11-08

- Neu: **Eine eigene Block-Seite.** Statt dass ein geblockter Name still scheitert, kann
  JustDNS jetzt eine Seite ausliefern, die erklärt, *dass diese Seite gesperrt ist* —
  über HTTP und, mit einem gespeicherten Zertifikat, über HTTPS. Schalte sie unter
  **Einstellungen → Block-Seite** ein, setze die Server-IP, auf die geblockte Namen
  zeigen sollen, wähle ein Zertifikat und schreibe eigene Überschrift und Text. (Über
  HTTPS ist eine Zertifikatswarnung für die geblockte Domain unvermeidbar, ohne die
  Verbindung aufzubrechen — das tut JustDNS nie; über reines HTTP erscheint die Seite
  ohne Warnung. Die Block-Seite nutzt die Ports 80 und 443 des Hosts, die dein Compose
  veröffentlichen muss.)
- Neu: **Ein zentraler Zertifikatsspeicher.** Zertifikate liegen jetzt an einer Stelle
  unter **System → Zertifikate**: gib jedem einen Namen, **erzeuge** ein
  selbstsigniertes oder **lade** dein eigenes **hoch** und wähle es dann für DoT, DoH
  *und* die Block-Seite aus einem Dropdown — ohne erneuten Upload. Ein
  **Erneuern**-Knopf ersetzt ein Zertifikat an Ort und Stelle, nachdem geprüft wurde,
  dass der Ersatz aktuell gültig ist, sodass jede nutzende Funktion weiterarbeitet. Dein
  bestehendes Zertifikat wird automatisch als **Standard** übernommen.
- Geändert: **DoT und DoH wählen jetzt ein Zertifikat aus dem Speicher** statt eines
  eigenen Selbstsigniert/Hochgeladen-Umschalters. Beide starten auf **Standard**, es
  ändert sich also nichts, bis du etwas anderes wählst.
- Geändert: **Die Seitenleiste ist aufgeräumter.** Die Navigation ist in einklappbare
  Gruppen **Regeln** und **System** gegliedert, damit die Liste kurz bleibt; die Gruppe
  mit deiner aktuellen Seite klappt von selbst auf.

## [0.18.0] - 2026-11-08

- Neu: **Die System-Seite zeigt, was der DNS-Dienst wirklich tut.** Betriebliche
  Ereignisse, die früher unsichtbar waren, landen jetzt im Diagnose-Protokoll: ein
  Upstream-Resolver, der ungesund wird und sich erholt (einmal pro Wechsel, nicht pro
  Abfrage), jeder Listen-Abgleich mit Eintragszahl und Download-Dauer, eine **Warnung**,
  wenn ein Feed plötzlich die meisten Einträge verliert (wahrscheinlich kaputte Quelle),
  eine DNSSEC-Verletzung, und wenn Einstellungen oder ein Zeitplan-Fenster greifen.
- Neu: **Ein Ausführlichkeits-Schalter auf der System-Seite.** Hebe die Live-Stufe auf
  *Debug* oder *Trace*, um ein Problem live zu beobachten – ohne Neustart – und stell
  danach wieder auf *Normal*. Er ist bewusst vorübergehend: Ein Neustart kehrt zur
  Normalstufe zurück, damit eine vergessene Debug-Sitzung nicht die Platte vollschreibt.
- Neu: **Das Diagnose-Protokoll nach Kategorie filtern** (DNS & Upstreams, Listen,
  Web & HA, …), um ein Teilsystem zu beobachten, ohne dass der Rest vorbeiscrollt.

## [0.17.0] - 2026-11-08

- Neu: **Einen Cluster-Knoten entfernen klappt sauber und bleibt.** Einen Partner
  entfernen (das × auf seiner Karte) oder den Cluster verlassen fragt jetzt zuerst nach
  und benachrichtigt dann die anderen Knoten — der entfernte Knoten verschwindet
  mesh-weit, statt als unerreichbare „Leiche" liegenzubleiben, die jeder Knoten weiter
  anzusprechen versucht. Technisch ist ein Entfernen jetzt ein Roster-Tombstone, der mit
  dem Abgleich reist, sodass die Kopie eines anderen Knotens ihn nicht wieder aufwecken
  kann; einen versehentlich entfernten Knoten holst du durch erneutes Verbinden zurück.
- Behoben: **Die App aktualisiert auf die neue Version statt eine alte zu zeigen.** Die
  Web-App — vor allem als Handy-App auf dem Startbildschirm — konnte eine monatealte
  Version anzeigen, weil die App-Shell und ihr Service Worker unbegrenzt gecacht wurden.
  Sie werden jetzt immer neu geprüft, während die inhaltsgehashten Dateien gecacht
  bleiben — eine neue Version wird beim nächsten Aufruf übernommen. Nach dem einmaligen
  Update auf diese Version die App am Handy einmal neu laden (oder entfernen und neu
  hinzufügen), um den alten Cache zu leeren; spätere Updates erscheinen dann von selbst.

## [0.16.1] - 2026-11-07

- Behoben: **Keine „could not persist HA state"-Meldung mehr auf Installationen ohne
  gesetztes Datenverzeichnis.** Die Hochverfügbarkeit war der einzige Speicher, dessen
  Datei standardmäßig unter `/data` statt im Arbeitsverzeichnis lag; eine Installation
  ohne `JUSTDNS_DATA_DIR` (ein lokaler oder Nicht-Docker-Lauf) meldete daher bei jedem
  Speichern „No such file or directory". Der Standard ist jetzt das Arbeitsverzeichnis wie
  bei den anderen Speichern; das Docker-Image setzt `JUSTDNS_DATA_DIR=/data` explizit, ein
  normales Deployment ist also nicht betroffen.

## [0.16.0] - 2026-11-07

- Neu: **Geplante Berichte.** Eine neue Seite *Berichte* (nur Admin) verdichtet das
  Protokoll zu lesbaren täglichen oder wöchentlichen Zusammenfassungen — Anfragen gesamt,
  Block-Rate, mittlere Antwortzeit, die Aufteilung nach Quelle, DNSSEC-Urteile sowie die
  Top-Domains, geblockten Domains und Geräte. Beide Takte sind standardmäßig aus und
  konfigurierbar (Uhrzeit, beim Wochen-Report zusätzlich Wochentag), in der Zeitzone aus
  den Einstellungen. Die Zahlen gelten clusterweit, wie der Protokoll-Explorer. Berichte
  liegen auf der Datenplatte, werden in der App angesehen, per *Jetzt erzeugen* sofort
  erstellt und als druckbares HTML oder CSV heruntergeladen — verschickt wird nichts.
- Neu: **Das Protokoll zeigt per Hostname, welcher Server geantwortet hat.** In einem
  Hochverfügbarkeits-Verbund liest sich das Knoten-Abzeichen jeder Zeile nun als Hostname
  des antwortenden Knotens (der Host-Teil seiner Adresse) statt als kryptisches
  Knoten-ID-Präfix; die Zeilen des eigenen Knotens sind gedämpft und als dieser Knoten
  markiert. Auf einer Einzelinstanz bleibt das Abzeichen verborgen.
- Geändert: **Die Benutzer-Seite macht die Zwei-Faktor-Pflicht klarer.** Ein Banner
  *Zwei-Faktor für alle Konten verpflichtend* sitzt nun oben auf der Seite für die globale
  Pflicht, und die Pflicht je Konto ist in eine eigene Spalte *Pflicht* gewandert; solange
  die globale Pflicht an ist, zeigt der Schalter je Konto *Erzwungen*.

## [0.15.1] - 2026-11-07

- Neu: **Der Protokoll-Explorer kann nach Gerät oder Gruppe filtern.** Ein neuer Filter
  *Gerät / Gruppe* grenzt das Protokoll auf ein einzelnes benanntes Gerät oder eine ganze
  Gruppe ein. Ein als Adressbereich (CIDR) definiertes Gerät trifft jede beobachtete
  Adresse in seinem Bereich — nach derselben „spezifischstes Gerät gewinnt“-Zuordnung wie
  in der Gerätespalte des Protokolls.
- Behoben: **Die Verlaufsansicht zeigt jetzt das Datum neben der Uhrzeit.** Sobald ein
  Filter gesetzt ist und der Explorer die gesamte gespeicherte Historie liest, reichen
  die Einträge über mehrere Tage; die Zeit-Spalte trägt daher nun auch das Datum. Der
  Live-Verlauf bleibt reine Uhrzeit.

## [0.15.0] - 2026-11-07

- Neu: **Hochverfügbarkeit synchronisiert jetzt Protokoll und Statistik über den Cluster
  (Stufe C).** Jeder Knoten zieht die Protokolleinträge der anderen Knoten, sodass der
  *Protokoll*-Explorer auf jedem Knoten den gesamten Cluster-Verkehr über das
  Aufbewahrungsfenster zeigt und die Lebenszeit-Statistik nach einem Schwenk auf einen
  anderen Knoten nicht mehr bei null steht. Jede Protokollzeile trägt ein kleines
  Knoten-Badge, das zeigt, von welchem Knoten sie stammt. Nur der Explorer und die
  Gesamtzähler vereinigen sich — das Live-Dashboard (jüngste Anfragen, heutige
  Aktivität, Geräte- und Resolver-Ansichten) bleibt knotenlokal.
- Neu: **Ein geführter Assistent „Weiteren Knoten hinzufügen" für den dritten und
  vierten Knoten.** Die Knotenliste führt dich jetzt Schritt für Schritt durch das
  Hinzufügen — HA einschalten, denselben Schlüssel setzen, eine Seed-Adresse eintragen —
  mit einem Live-Knotenzähler und einem Hinweis, wenn der Cluster bei vier voll ist.
- Neu: **Der gemeinsame Schlüssel lässt sich zum Kopieren an einen neuen Knoten
  anzeigen.** Ein Admin kann den Schlüssel auf der HA-Seite anzeigen und kopieren (ein
  per Umgebungsvariable gepinnter Schlüssel wird nie angezeigt und bleibt außerhalb der
  App verwaltet). Das Anzeigen wird im Audit-Log vermerkt.
- Geändert: **Die Protokoll-Aufbewahrung wird jetzt durchgesetzt.** *Einstellungen →
  Protokoll → Aufbewahrung* (standardmäßig sieben Tage) war bisher wirkungslos — das Log
  wuchs unbegrenzt. Es werden nun tatsächlich ältere Einträge auf jedem Knoten gelöscht,
  und dasselbe Fenster begrenzt, was die Hochverfügbarkeit synchronisiert. Wenn du mehr
  als die eingestellte Zahl an Tagen aufbewahrt hast, erhöhe die Aufbewahrung vor dem
  Update, um sie zu behalten.
- Behoben: **Die Version eines Partners wird nach dessen Update korrekt angezeigt.** Die
  Knotenliste fror die Version jedes Partners im Moment der Paarung ein, sodass ein
  Knoten, der ohne Neu-Paarung aktualisierte, weiter seine alte Version zeigte. Die
  Version wird jetzt in jedem Sync-Zyklus aufgefrischt.

## [0.14.0] - 2026-11-07

- Neu: **Hochverfügbarkeit umfasst jetzt bis zu vier Knoten — als selbst aufbauendes
  Mesh.** Statt zwei Knoten zu paaren, legst du die eigene Adresse jedes Knotens fest und
  lässt einen neuen Knoten irgendeinem bestehenden beitreten; den Rest findet er über
  einen gegossipten Roster und vermascht sich von selbst mit allen. Jeder Knoten gleicht
  direkt mit jedem anderen ab, sodass ein ausgefallener Knoten den Abgleich der übrigen
  nie unterbricht und ein zurückkehrender Knoten von allein aufholt. Die HA-Seite wird zur
  Knotenliste — jeder Knoten mit Zustand, Adresse, Version und letztem Abgleich — mit
  Entfernen je Knoten und einem „Cluster verlassen".
- Behoben: **Ein HA-Abgleich kann die Zwei-Faktor-Anmeldung nicht mehr abschalten.** Als
  die Knoten erstmals Benutzer synchronisierten, wurde ein Konto als Ganzes per
  „neuester gewinnt" zusammengeführt — ein Knoten, dessen Kopie einen späteren Zeitstempel
  trug, aber keine MFA, konnte so allen die MFA nehmen. Bestätigte MFA wird jetzt eigens
  zusammengeführt: Hat einer der Knoten sie für ein Konto, behalten beide sie und
  konvergieren auf „MFA aktiv". Richte die MFA einmal auf dem Knoten neu ein, der sie
  haben soll — sie überträgt sich dann und bleibt. MFA entfernen ist jetzt bewusst pro
  Knoten — auf jedem Knoten löschen (siehe HA-Anleitung).

## [0.13.1] - 2026-11-07

- Behoben: **Der Name eines Knotens wandert nicht mehr über den HA-Verbund.** Der
  Anzeigename der Instanz und der DoT/DoH-Zertifikats-Hostname steckten mit in den
  synchronisierten Einstellungen — eine Änderung auf einem Knoten überschrieb den
  anderen, und beide trugen am Ende denselben Namen. Beide gelten jetzt als knotenlokal
  und werden nie mehr mitsynchronisiert. Benenne nach dem Update jeden Knoten einmal
  neu; danach bleiben die Namen stabil.

## [0.13.0] - 2026-11-07

- Neu: **Hochverfügbarkeit synchronisiert jetzt auch Benutzer und Logins (Stufe B).**
  In einem HA-Verbund wandern alle Konten mit Rolle, Passwort und Zwei-Faktor
  (TOTP-Secret und Wiederherstellungscodes) auf beide Knoten — dieselben Logins und
  dieselbe erzwungene MFA gelten überall. Bei Namensgleichheit entscheidet beim ersten
  Zusammenführen deine Gewinner-Wahl; danach gewinnt die neuere Änderung. Login-Sitzungen
  bleiben bewusst knotenlokal (du meldest dich an jedem Knoten separat an).
- Sicherheit: **Der Sync-Schlüssel ist jetzt so heikel wie die Passwort-Datenbank.**
  Der Snapshot trägt ab sofort Passwort-Hashes und TOTP-Secrets; der Assistent verlangt
  darum einen Schlüssel von mindestens 16 Zeichen, und die Anleitung empfiehlt, nur über
  TLS zu paaren und bei Verdacht auf einen offengelegten Schlüssel alle Passwörter neu
  zu setzen.

## [0.12.1] - 2026-11-07

- Behoben: **Die HA-Paarung ließ sich nicht herstellen.** Der Knoten-Handshake
  (`/api/ha/hello`) verlangte eine bereits bestehende Paarung — beim allerersten
  Verbinden, wenn noch kein Knoten einen Partner hat, scheiterte er deshalb immer
  mit 404. Der Handshake antwortet jetzt, sobald die Hochverfügbarkeit aktiv und
  der gemeinsame Schlüssel gesetzt ist (der Schlüssel ist die eigentliche
  Absicherung), sodass sich zwei frische Knoten verbinden können.
- Geändert: **Der Verbinden-Schritt zeigt jetzt die eigene Adresse zum Kopieren.**
  Unter *Partner verbinden* steht die Adresse dieser Instanz mit Kopier-Knopf — so
  tauschst du nur zwei URLs über Kreuz: jede Knotenadresse ins Partnerfeld des anderen.

## [0.12.0] - 2026-11-07

- Neu: **Hochverfügbarkeit — zwei Server synchron halten (Stufe A).** Betreibe einen
  zweiten JustDNS, der mit dem ersten synchron bleibt, sodass jeder antworten kann und
  du einen zum Aktualisieren oder Neustarten abschalten kannst, ohne dass das Netz es
  merkt. Beide Knoten sind gleichwertig — beide beschreibbar, Änderungen fließen in
  beide Richtungen und werden zusammengeführt (die neuere gewinnt) —, es gibt also
  keinen festen Primary. Eine neue Admin-Seite, *Hochverfügbarkeit*, führt dich
  durch: einschalten, gemeinsamen Schlüssel setzen und den Partner über seine Adresse
  verbinden. Beim ersten Verbinden zweier getrennt eingerichteter Knoten triffst du
  eine Wahl — bei echten Konflikten gewinnt dieser Knoten oder der Partner —, und
  alles, was nur auf einer Seite existiert, bleibt immer erhalten. Diese Stufe
  synchronisiert Einstellungen, Listen, Rewrites, Geräte, Gruppen und Zeitpläne;
  Benutzer und Statistiken folgen in späteren Stufen. Sie ist **standardmäßig aus**
  und tut nichts, bis du sie aktivierst und paarst. JustDNS gleicht ab und zeigt den
  Zustand des Partners, schwenkt den Verkehr aber nicht selbst um — trage bei deinen
  Clients beide Knoten ein (zwei Resolver-IPs oder eine externe virtuelle IP). Siehe
  die neue [Anleitung zur Hochverfügbarkeit](docs/guides/high-availability.de.md).

## [0.11.0] - 2026-11-07

- Neu: **Das gesamte Abfrageprotokoll filtern und durchsuchen.** Die *Protokoll*-Seite
  bekommt eine Filterschiene: das Protokoll nach Quelle (Geblockt, Cache, Upstream,
  Lokal, Rewrite), Record-Typ, Antwortcode, Resolver und einem Von/Bis-Zeitraum
  eingrenzen und mit „Ältere laden" durch die **gesamte gespeicherte Historie**
  zurückblättern — nicht nur die letzten hundert Einträge im Arbeitsspeicher. Der
  Live-Verlauf funktioniert wie bisher, solange kein Filter gesetzt ist; sobald einer
  gesetzt wird, pausiert die Live-Aktualisierung und die Ansicht liest direkt aus dem
  dauerhaften Speicher auf der Platte. Das Suchfeld trifft weiterhin den abgefragten
  Namen und die Client-Adresse (im Live-Verlauf zusätzlich den Gerätenamen).

## [0.10.3] - 2026-11-07

- Geändert: **Alte Images werden nach einem Update automatisch aufgeräumt.** Jedes
  Update behält jetzt genau zwei Images auf dem Host — die eben installierte Version
  und die davor — und entfernt alles Ältere von selbst. Ein Zurückrollen in einem
  Schritt bleibt möglich, während der Speicher nicht mehr vollläuft; die manuelle
  Rückfrage „altes Image löschen?" nach einem Update entfällt damit. Nichts zu
  entscheiden, nichts zu klicken.

## [0.10.2] - 2026-11-07

- Neu: **Öffentliche Container-Images in der GitHub Container Registry (ghcr.io).** Ein
  GitHub-Actions-Workflow baut und veröffentlicht das JustDNS-Image (und das
  Updater-Sidecar) bei jedem Release auf `ghcr.io`, und die offizielle Compose-
  Installation zieht standardmäßig von dort — läuft also überall out of the box, ohne
  Registry-Login, passend zu den öffentlichen GitHub-Tags, die das In-App-Update schon
  prüft. Zum Selbst-Hosten lässt sich `JUSTDNS_IMAGE` weiter auf ein eigenes Registry
  zeigen.

## [0.10.1] - 2026-11-07

- Geändert: **Der Update-Dialog zeigt den echten Datenpfad der Instanz.** Der Hinweis
  zum Sicherungspfad nennt jetzt das tatsächlich genutzte Datenverzeichnis statt eines
  festen `/data`, sodass der „muss dauerhaft sein"-Hinweis auch stimmt, wenn die Daten
  woanders eingehängt sind.

## [0.10.0] - 2026-11-07

- Neu: **Updates in der App.** JustDNS prüft jetzt selbstständig auf GitHub nach
  neuen Versionen und zeigt eine neue Ausgabe auf der Seite **System & Diagnose** —
  mit Änderungsprotokoll und einem **Jetzt updaten**-Knopf — sowie einem dezenten
  Banner für Admins. Ein Klick legt eine Konfigurationssicherung an (an einem
  vorgeschlagenen, dauerhaften Pfad auf dem Datenträger, plus einer herunterladbaren
  Wiederherstellungsdatei), lädt die neue Version und startet den Container neu;
  danach wird gefragt, ob das alte Image gelöscht werden soll. Kein SSH, keine
  `docker`-Befehle. Die Update-Quelle sind öffentliche GitHub-Tags, also funktioniert
  es ohne Token out of the box. Ein-Klick-Updates treibt ein kleines, isoliertes
  **Updater-Sidecar** in der neuen offiziellen `deploy/docker-compose.yml`; der
  DNS-Prozess bekommt den Docker-Socket nie. Eine Installation ohne Sidecar zeigt
  stattdessen einen fertigen Befehl zum Kopieren. Die Update-Prüfung ist
  standardmäßig an und abschaltbar; die gesamte Funktion ist admin-only und
  auditiert. Siehe die [Update-Anleitung](docs/guides/updates.de.md).

## [0.9.1] - 2026-11-06

- Geändert: **Blockierte Dienste zeigen jetzt echte Marken-Logos.** Jede
  Dienst-Karte trägt das echte Markenzeichen (Facebook, TikTok, YouTube,
  WhatsApp, …) statt einer farbigen Initiale, sodass der Katalog auf einen Blick
  lesbar ist. Die Logos sind in die App gebündelt — zur Laufzeit wird kein
  externer Icon-Dienst kontaktiert. Ein Dienstname steht jetzt immer in einer
  Zeile, der Schalter in einer eigenen Zeile. (Disney+ behält eine Buchstaben-
  Kachel, da sein Zeichen im verwendeten Icon-Set nicht verfügbar ist.)

## [0.9.0] - 2026-11-06

- Neu: **Blockierte Dienste.** Eine neue Seite **Blockierte Dienste** (unter Regeln)
  bietet einen kuratierten Katalog bekannter Produkte — soziale Netzwerke, Video- und
  Musikdienste, Messenger, Spiele-Stores — je als einzelnen Schalter, der den ganzen
  Dienst sperrt, indem er die Domains bündelt, auf die er angewiesen ist, statt diese
  von Hand aufzuspüren. Der Schalter auf dieser Seite setzt den **globalen Standard**
  fürs ganze Netzwerk; in den Geräte-, Gruppen- und
  [Zeitplan](docs/guides/schedules.de.md)-Editoren bekommt jeder Dienst dieselbe
  Drei-Zustand-Steuerung **Erben / An / Aus** wie eine Sperrliste — so kannst du
  TikTok überall sperren, aber auf dem eigenen Handy freigeben, oder einen Dienst nur
  für eine Gruppe zu festen Zeiten sperren. Eine **Freigabe gewinnt immer** gegen einen
  gesperrten Dienst, und das [Abfrage-Protokoll](docs/guides/query-log.de.md) nennt den
  Dienst als Grund einer Sperre. Dienste sind **standardmäßig aus**. Siehe die
  [Anleitung zu blockierten Diensten](docs/guides/blocked-services.de.md).

## [0.8.0] - 2026-11-06

- Neu: **Prometheus-Metrik-Endpunkt.** JustDNS kann seine Betriebskennzahlen —
  Abfragezahlen, Cache-Treffer, Block-Entscheidungen, DNSSEC-Urteile, Cache- und
  Listengrößen, Listener-Zustand, aktive Geräte und Abfragelatenz — nun unter
  `GET /metrics` im Prometheus-Textformat bereitstellen, sodass du sie in ein
  bestehendes Monitoring- und Alarmierungssystem einlesen kannst. Der Endpunkt läuft
  über denselben Web-Port wie das Dashboard, ein zusätzlicher Port muss also nicht
  geöffnet werden. Er ist **standardmäßig aus** und schaltet sich erst ein, wenn du
  ein Bearer-Token setzt (`JUSTDNS_METRICS_TOKEN`): ohne Token antwortet er mit 404,
  mit Token muss ein Scraper das Token mitschicken, sonst kommt 401. Ein Scrape liest
  nur die In-Memory-Zahlen, die das Dashboard ohnehin vorhält, und berührt damit nie
  die Abfragedatenbank. Siehe den [Prometheus-Metriken-Leitfaden](docs/guides/metrics.de.md).

## [0.7.1] - 2026-11-06

- Behoben: **Die Versionskachel der System-Seite zeigt jetzt die laufende Version.**
  Sie meldete die interne Build-Version (`0.1.0`) statt der tatsächlichen Version
  (zum Beispiel `v0.7.0`), weil das Container-Image die Version nicht an den
  Server-Prozess durchreichte. Der Fuß des Dashboards war schon korrekt; nun
  stimmt die Diagnose-Kachel damit überein.

## [0.7.0] - 2026-11-06

- Neu: **Seite „System & Diagnose".** Eine neue **System**-Seite (nur Admin, unter
  System) gibt Technikern den Blick „läuft alles, und wenn nicht, wo klemmt's?" –
  ohne in `docker logs` steigen zu müssen. Oben **Laufzeit-Status**-Kacheln: die
  laufende Version und die Laufzeit, welche DNS-Dienste aktiv sind (UDP, TCP, DoT,
  DoH), der letzte Abgleich der Block-/Allow-Listen (rot markiert, wenn er
  fehlschlug), die Größe des Antwort-Caches, die geladenen Listengrößen und die Zahl
  der aktiven Geräte. Darunter ein laufendes **Diagnose-Protokoll** der betrieblichen
  Ereignisse des Servers – Listener- und Zertifikatsprobleme, Feed-Fehler und
  Ähnliches –, das sich nach Schwere filtern (alle / Warnungen+ / nur Fehler),
  durchsuchen und **als .txt herunterladen** lässt. Jeder sichtbare Fehler löst einen
  roten Hinweis aus und wird im Protokoll hervorgehoben.
- Neu: **Diagnose-Protokolle bleiben jetzt erhalten.** Das betriebliche Protokoll
  des Servers ging bisher nur auf die Standardausgabe und war damit nach jedem
  Neustart weg. Es wird nun zusätzlich im Arbeitsspeicher gehalten (für die neue
  Seite) und in eine **rotierende Datei auf der Platte** geschrieben (im Container
  unter `/data/logs`), die standardmäßig die **letzten 7 Tage** aufbewahrt. Die
  Aufbewahrung ist einstellbar (`JUSTDNS_SYSLOG_RETENTION`), und die Datei lässt sich
  ganz abschalten (`JUSTDNS_SYSLOG=off`), während das Protokoll im Dashboard bleibt.
  Das ist das **System-/Diagnose-Protokoll** (wie es dem Server selbst geht); das
  Abfrage-Protokoll, was deine Geräte nachgeschlagen haben, bleibt unverändert.
- Neu: **Health-Endpunkt.** Ein unauthentifiziertes `GET /api/health` meldet, dass
  JustDNS bedient (nur Status und Laufzeit – am offenen Endpunkt keine Version und
  keine Interna), und der Container trägt jetzt einen Docker-**HEALTHCHECK**, der ihn
  nutzt, damit ein Orchestrator oder Uptime-Monitor eine gesunde Instanz von einer
  hängenden unterscheiden kann. Siehe den
  [Leitfaden „System & Diagnose"](docs/guides/system-logs.de.md).

## [0.6.1] - 2026-11-06

- Behoben: **DNSSEC weist keine legitimen Domains mehr ab.** Bei eingeschalteter
  Validierung wurden einwandfreie Seiten – darunter unsignierte Domains und große
  Content-Netzwerke – fälschlich als **Manipuliert** eingestuft und mit SERVFAIL
  abgewiesen, sodass sie nicht mehr luden. JustDNS verlässt sich jetzt auf das Urteil
  des validierenden Upstream-Resolvers (angefragt über das DNSSEC-Signal „DO", ein
  echter Fehler per „CD"-Wiederholung bestätigt), statt die Signaturkette über einen
  Forwarder selbst nachzuprüfen, was nicht zuverlässig möglich war. Eine unsignierte
  Domain wird jetzt korrekt als **Ungesichert** gemeldet und löst normal auf, während
  eine tatsächlich manipulierte oder fehlerhaft signierte Antwort weiterhin abgewiesen
  wird. Siehe die [DNSSEC-Anleitung](docs/guides/dnssec.de.md).

## [0.6.0] - 2026-11-06

- Neu: **DNSSEC-Validierung.** JustDNS kann die kryptografischen Signaturen auf
  DNS-Antworten jetzt selbst prüfen und eine **manipulierte oder fehlerhaft
  signierte Antwort mit SERVFAIL abweisen**, statt eine gefälschte Adresse
  zurückzugeben. Eine neue **DNSSEC**-Seite (unter Überwachung) zeigt das Urteil für
  die letzten Abfragen — **Gesichert**, **Ungesichert**, **Manipuliert** oder
  **Unbestimmt** — mit vier Zähler-Karten, auf die du zum Filtern tippen kannst,
  einem roten Warnbanner, sobald eine manipulierte Antwort abgewiesen wurde, und
  hervorgehobenen Zeilen für manipulierte Antworten. Die Validierung ist
  standardmäßig aus und wird in der Server-Konfiguration (`JUSTDNS_DNSSEC`)
  eingeschaltet. Siehe die [DNSSEC-Anleitung](docs/guides/dnssec.de.md).

## [0.5.2] - 2026-11-06

- Geändert: **übersichtlichere Zwei-Faktor-Spalte auf der Benutzer-Seite.** Die
  „Aktiv"-Anzeige und der „Pflicht"-Schalter klebten bisher aneinander und wirkten
  wie ein Klumpen. Jetzt ist der Status ein ruhiges Badge und „Pflicht" ein echter
  Ein/Aus-Schalter mit Abstand – in der Benutzer-Tabelle wie im Anlegen-Dialog.

## [0.5.1] - 2026-11-06

- Geändert: **mehr Platz auf breiten Bildschirmen.** Die Verwaltungsseiten nutzten
  eine zu schmale Spalte, sodass Übersicht, Benutzer und Audit-Log gequetscht
  wirkten und daneben Platz verschenkten. Der Inhaltsbereich ist jetzt breiter, und
  die Tabellen für Benutzer und Audit-Log nutzen die volle Breite, damit sich ihre
  Spalten nicht mehr zusammendrängen – während die Konto-Formulare in angenehmer
  Lesebreite bleiben.

## [0.5.0] - 2026-11-06

- Geändert: **übersichtlichere Navigation und eine aufgeräumte Verwaltung.** Das
  obere Menü ist jetzt eine gruppierte **Seitenleiste** – Überwachung, Regeln und
  System –, sodass Benutzerverwaltung und Audit-Log einen eigenen, sichtbaren Platz
  haben, statt hinter deinem Namen zu stecken. Am Handy fährt die Seitenleiste über
  einen Menü-Knopf aus, während die häufigsten Seiten weiter mit einem Tipp in der
  unteren Leiste liegen. Neue Konten legst du über einen Dialog mit einem einzigen
  Knopf **+ Benutzer anlegen** an – so bleibt die Benutzer-Seite eine saubere
  Kontenliste –, und das Passwort-Formular auf der Konto-Seite steht in einer
  aufgeräumten Spalte.

## [0.4.0] - 2026-11-06

- Neu: **Benutzer, Rollen & Zwei-Faktor-Anmeldung.** JustDNS ist nicht länger ein
  einzelner Admin. Du kannst jetzt weitere Konten anlegen und jedem eine **Rolle**
  geben: *Administrator* (Vollzugriff), *Bearbeiter* (Filterinhalte ändern –
  Listen, Rewrites, Geräte, Gruppen, Zeitpläne) oder *Betrachter* (nur lesen). Ein
  Konto von vor dieser Änderung bleibt vollwertiger Administrator. Anmeldungen
  lassen sich per **Zwei-Faktor-Authentifizierung** absichern: einen QR-Code in
  eine Authenticator-App scannen, die zehn einmaligen Wiederherstellungscodes
  aufbewahren und fortan nach dem Passwort einen 6-stelligen Code eingeben. Ein
  Administrator kann Zwei-Faktor für alle (in den Einstellungen) oder für einzelne
  Personen (auf der neuen Seite **Benutzer**) **verpflichtend** machen und ein
  Passwort oder einen verlorenen zweiten Faktor zurücksetzen. Ein neues
  **Audit-Log** hält die jüngsten Anmeldungen sowie Konto- und
  Einstellungs­änderungen fest – nie ein Geheimnis, nur wer wann was getan hat.
  Wiederholt falsche Passwörter oder Codes werden ratenbegrenzt, und der letzte
  Administrator kann nie ausgesperrt werden. Siehe die
  [Anleitung](docs/guides/users-roles-mfa.de.md). Konten und Zwei-Faktor bleiben
  bewusst aus Konfigurations-Sicherungen heraus.

## [0.3.0] - 2026-11-06

- Neu: **Zeitpläne.** Eine neue Seite **Zeitpläne** lässt dich nach der Uhr
  filtern. Ein Zeitplan ist ein wiederkehrendes Wochenfenster — wähle die
  Wochentage und eine Start-/Endzeit — das im geöffneten Zustand sein Ziel entweder
  komplett **pausiert** („Internet aus") oder zusätzliche Listen einschaltet und
  einzelne Domains sperrt oder erlaubt. Richte es auf alle, auf eine Gerätegruppe
  oder auf ein einzelnes Gerät. Fenster dürfen über Mitternacht laufen (22:00–07:00
  deckt die Nacht ab) und werden in einer **selbst gewählten Zeitzone** unter den
  Einstellungen gelesen, sodass „Schlafenszeit" auch über die Sommerzeit-Umstellung
  hinweg lokal bleibt. Eine Pause lässt deine Immer-erlauben-Liste weiterhin durch,
  ein Schulportal oder eine Notfallnummer bleibt also erreichbar. Deaktiviere einen
  Zeitplan für die Ferien mit einem Schalter, ohne ihn zu löschen. Siehe die
  [Anleitung](docs/guides/schedules.de.md). Zeitpläne sind in deiner Sicherung
  enthalten.

## [0.2.5] - 2026-11-06

- Verbessert: **aufgeräumte Übersicht.** Die Übersicht ist jetzt in klare Karten
  gegliedert — eine Kopfkarte für die Gesamtzahlen, die Live-Rate mit ihrem
  24-Stunden-Diagramm, eine Reihe mit den Werten der letzten 24 Stunden, die
  aktivsten Geräte und die Resolver-Antwortzeiten nebeneinander sowie darunter
  die zuletzt aufgelösten Anfragen. Alle bisherigen Werte sind weiterhin da;
  Gesamt- und 24-Stunden-Zahlen sind nun beschriftet, damit sie sich nicht mehr
  ähneln.

## [0.2.4] - 2026-11-06

- Wartung: **Sicherheitsaktualisierung der Upstream-DNS-Bibliothek.** JustDNS nutzt
  die Bibliothek hickory-dns, um mit den Resolvern zu sprechen, an die es
  weiterleitet — auch über DoT und DoH. Sie wurde aktualisiert, um drei gemeldete
  Sicherheitsprobleme zu schließen: eines, bei dem ein fehlgeschlagener
  DNSSEC-Prüfvorgang verborgen statt gemeldet werden konnte, eines, bei dem
  unzusammenhängende Einträge einer Antwort verfolgt werden konnten, und eines, bei
  dem eine präparierte Antwort beim Zusammenbauen einer Antwort die CPU auslasten
  konnte. An der Bedienung von JustDNS ändert sich nichts.

## [0.2.3] - 2026-11-06

- Neu: **Resolver-Antwortzeiten.** Die **Übersicht** zeigt jetzt, wie gut jeder
  Upstream-Resolver, an den du weiterleitest, abschneidet — mit Namen aufgeführt, der
  aktivste zuerst, mit der **Median**-Antwortzeit (für das 95. Perzentil über die
  Zeile fahren) und wie viele Antworten er in den letzten 24 Stunden gegeben hat. Es
  zählen nur weitergeleitete Abfragen, du erkennst also auf einen Blick, welcher
  Resolver tatsächlich antwortet und ob einer dauerhaft langsamer ist als die anderen.
  Die Werte überstehen wie die übrigen Statistiken einen Neustart.

## [0.2.2] - 2026-11-06

- Neu: **Top-Domains pro Gerät.** Auf der Seite **Geräte** öffnet die Schaltfläche
  **Top-Domains** bei jeder Zeile die meistgefragten Domains der letzten 24 Stunden
  für genau dieses Gerät, die häufigste zuerst und mit Anzahl. So siehst du auf einen
  Blick, womit ein einzelnes Gerät am meisten spricht. Die Auswertung übersteht wie
  die übrigen Statistiken einen Neustart.

## [0.2.1] - 2026-11-05

- Geändert: **die Verschlüsselungs-Einstellungen sind jetzt an einem Ort.**
  „Verschlüsseltes Client-DNS“ und die Upstream-Verschlüsselung liegen nun in
  einer gemeinsamen Kategorie **Verschlüsselung** (im Experten-Modus), aufgeteilt
  nach den beiden Richtungen: deine Geräte zu JustDNS (DoT/DoH) und JustDNS zu den
  Upstream-Resolvern.

- Verbessert: **die Seite für verschlüsseltes Client-DNS führt dich jetzt.**
  Zuerst den Hostnamen setzen — ohne ihn lassen sich DoT und DoH nicht einschalten
  (das Feld wird stattdessen markiert). Zertifikat-Download/-Upload und die
  kopierfertigen Endpunkt-Adressen erscheinen erst, wenn ein Endpunkt tatsächlich
  läuft, damit die Seite übersichtlich bleibt.

- Behoben: **besser lesbare Einstellungstexte.** Beschreibungen wirken nicht mehr
  gequetscht.

- Wartung: Sicherheitsupdates für das Basis-Image (Debian) und eine
  Web-Abhängigkeit (react-router).

## [0.2.0] - 2026-11-05

- Neu: **verschlüsseltes Client-DNS.** JustDNS ist jetzt von den eigenen Geräten
  über eine verschlüsselte Verbindung erreichbar, nicht nur im Klartext auf Port 53.
  Schalte unter **Einstellungen → Verschlüsseltes Client-DNS** wahlweise
  **DNS-over-TLS (DoT)** auf Port 853 — das, was Android „Privates DNS“ nennt — und/oder
  **DNS-over-HTTPS (DoH)** unter `/dns-query` ein. Deine Geräte- und Gruppenregeln
  gelten für verschlüsselte Clients genauso wie bisher.

- Neu: **Zertifikate nach Wahl.** Standardmäßig erzeugt JustDNS ein eigenes
  Zertifikat; lade die kleine CA auf der Einstellungsseite herunter und installiere
  sie einmalig auf jedem Gerät. Oder lade dein eigenes Zertifikat samt Schlüssel
  hoch (z. B. von einer internen CA oder per ACME). Die Seite zeigt den
  SHA-256-Fingerabdruck des Zertifikats und kopierfertige Endpunkt-Adressen zum
  Einrichten von Handy oder Browser. Das Zertifikat liegt auf dem Daten-Volume und
  übersteht so Updates und Neustarts; eine Schritt-für-Schritt-Anleitung (inklusive
  CA-Installation unter Windows, macOS, iOS, Android und Linux) steht im Handbuch.

## [0.1.32] - 2026-11-05

- Geändert: **die Antwortzeit auf der Übersicht zeigt nur noch den Median.** Die
  große Zahl unter „Letzte 24 Stunden“ ist die typische Auflösungszeit (der Median)
  und damit bei einem Cache-lastigen Setup angenehm niedrig — der Durchschnitt, den
  eine einzelne langsame Upstream-Abfrage hochziehen konnte, und die zusätzlichen
  Perzentile werden nicht mehr angezeigt, damit die Zahl auf einen Blick eindeutig
  ist.

## [0.1.31] - 2026-11-05

- Behoben: **das Bearbeiten einer Gruppe öffnet keine leere Seite mehr.** Beim
  Öffnen des Editors einer frisch angelegten Gruppe (noch ohne Regeln) konnte die
  Seite leer bleiben. Er öffnet jetzt jedes Mal korrekt.

- Geändert: **der Bereich „Gruppen“ steht jetzt oben auf der Geräte-Seite**, und die
  Geräteliste ist **standardmäßig eingeklappt** hinter einer beschrifteten Schaltfläche
  mit Anzahl. So erreichst du die Gruppen, ohne erst an jedem Gerät vorbeizuscrollen,
  und klappst die Liste nur bei Bedarf auf.

- Verbessert: **die Listen-Schalter je Gerät und Gruppe erklären sich selbst.** Der
  dreistufige Schalter neben jeder Sperrliste trägt jetzt eine kurze Erklärung zu
  **Erben / An / Aus** (insbesondere, dass „Aus“ eine Liste für diesen Bereich
  abschaltet, auch wenn sie oben an ist). Stehen nur die zwei eingebauten Objekte
  bereit, weist ein Hinweis, woher weitere Listen kommen — aktiviere unter den
  fertigen Listen eine Sperrliste oder füge eine eigene per URL hinzu, dann erscheint
  sie hier zum Zuweisen je Gerät oder Gruppe.

## [0.1.30] - 2026-11-05

- Neu: **Filterung pro Gerät und pro Gruppe.** Bisher hat JustDNS jeden Client
  gleich gefiltert. Auf der Seite „Geräte“ kannst du jetzt einem einzelnen Gerät
  oder einer ganzen **Gruppe** von Geräten eigene Regeln zusätzlich zur globalen
  Vorgabe geben: einzelne Sperrlisten **an**- oder **ausschalten** und einzelne
  Domains **immer erlauben** oder **immer sperren** — eine Freigabe gewinnt weiter
  über jede Sperre. Die Regeln stapeln sich: ein Gerät erbt die Regeln seiner
  Gruppe, die Gruppe erbt die globale Vorgabe — du stellst also nur ein, was
  abweicht. Jeder Editor zeigt „Hier aktiv“: die Sperrlisten, die nach dem
  Zusammenfalten wirklich gelten. Gruppen legst du im neuen Bereich „Gruppen“ an
  und weist ein Gerät in seinem Editor einer Gruppe zu. Alles steckt im Backup.

- Geändert: **die „Schutz-Stärke“-Stufe ist entfallen.** Der bisherige Schalter
  Aus / Minimal / Standard / Extrem (und der passende Schritt im Einrichtungs-
  Assistenten) ist durch die globalen Sperrlisten und die Schalter für Werbung/
  Schadsoftware ersetzt, die du schon unter Einstellungen siehst — das ist jetzt
  die Standard-Richtlinie, die Geräte und Gruppen verfeinern. Deine vorhandenen
  Listen und Schalter bleiben unberührt; nur die zusätzliche Stufen-Auswahl fällt
  weg.

## [0.1.29] - 2026-11-05

- Verbessert: **die Antwortzeit auf der Übersicht lässt sich nicht mehr so leicht
  verzerren.** Eine einzelne langsame Upstream-Abfrage konnte den reinen
  Durchschnitt unverhältnismäßig nach oben ziehen — gerade an ruhigen Tagen. Unter
  dem Wert stehen jetzt zusätzlich **Median und 95. Perzentil**: der Median ist die
  typische Anfrage — nahe null, wenn das meiste aus dem Cache kommt — während das
  95. Perzentil weiterhin den langsamen Ausläufer zeigt. So liest sich ein
  Cache-lastiger Betrieb so schnell, wie er wirklich ist, und ein einzelner
  Ausreißer dominiert die Zahl nicht mehr.

- Neu: **Geräte erkennen und benennen.** Auf der neuen Seite „Geräte“ gibst du
  den Clients in deinem Netzwerk Namen — einer einzelnen Adresse (z. B.
  `192.168.20.10` = „Wohnzimmer-TV“) oder einem ganzen Bereich in CIDR-Form (z. B.
  `192.168.30.0/24` = „Gäste-WLAN“). Protokoll und Übersicht sprechen dann in
  Namen statt in IP-Adressen, und die Suche im Protokoll findet Geräte auch über
  ihren Namen. Die Liste zeigt alle benannten Geräte und alle zuletzt gesehenen,
  noch unbenannten Clients mit „zuletzt gesehen“, Anzahl der Anfragen und einem
  Punkt für „gerade aktiv“. Pro Gerät sind ein Name, eine optionale Notiz und eine
  Geräte-Art wählbar. Wie lange ein Gerät nach seiner letzten Anfrage als „aktiv“
  gilt, stellst du in den Einstellungen ein (Standard 5 Minuten). Die Namen sind
  in Backups enthalten.

## [0.1.27] - 2026-11-02

- Neu: **wiederverwendbare Adressobjekte für Rewrites.** Gib einer Adresse einen
  Namen — etwa `reverse-proxy` für `192.168.20.9` — im neuen Abschnitt
  „Adressobjekte“ auf der Rewrites-Seite und zeige dann beliebig viele Rewrites
  auf dieses Objekt, statt die Adresse jedes Mal zu tippen. Änderst du die
  Adresse des Objekts einmal, folgen alle Rewrites, die darauf zeigen, auf einen
  Schlag. Ein Objekt kann mehrere Adressen halten (IPv4 und IPv6), und ein Objekt,
  das noch benutzt wird, lässt sich nicht versehentlich löschen — die Meldung
  nennt die Rewrites, die es noch verwenden. Objekte sind in Backups enthalten.

## [0.1.26] - 2026-11-02

- Neu: **Live-Statistik auf der Übersicht.** Die Übersicht zeigt jetzt eine
  Live-Anfragerate — umschaltbar zwischen pro Sekunde und pro Minute — dazu
  Kennzahlen der letzten 24 Stunden (Anfragen gesamt, davon geblockt und die
  durchschnittliche Antwortzeit) sowie die fünf aktivsten Clients mit ihrem
  Anteil an den Anfragen.

## [0.1.25] - 2026-11-02

- Neu: **das Dashboard zeigt die laufende Version.** Eine kleine Zeile am unteren
  Rand jeder Seite nennt jetzt z. B. „JustDNS v0.1.25“ — so siehst du auf einen
  Blick, welcher Stand auf einer Box läuft.
- Behoben: **die obere Leiste ist am Handy nicht mehr verdeckt.** Wenn JustDNS zum
  Startbildschirm hinzugefügt war, konnte der Statusbalken über dem Kopfbereich
  liegen und Sprachumschalter und Abmelden verdecken. Der Header lässt jetzt
  Platz für Statusbalken und Notch.

## [0.1.24] - 2026-11-02

- Neu: **JustDNS als App installieren und ein neu gestaltetes Handy-Erlebnis.**
  JustDNS lässt sich jetzt auf dem Handy oder am PC zum Startbildschirm
  hinzufügen und öffnet sich wie eine normale App — im Vollbild und mit eigenem
  Symbol; selbst bei kurz unterbrochener Verbindung zeigt es noch die zuletzt
  geöffnete Seite. Wenn eine Installation möglich ist, bietet eine kleine Leiste
  „JustDNS als App installieren“ auf Android und Chrome die Installation mit
  einem Tipp an oder zeigt auf dem iPhone den Schritt „Teilen → Zum
  Home-Bildschirm“.
- Verbessert: **die gesamte Oberfläche ist jetzt fürs Handy gemacht.** Auf einem
  kleinen Bildschirm wird das obere Menü zu einer unteren Leiste, die du mit dem
  Daumen erreichst, und jede Seite — Übersicht, Protokoll, Block/Allow, Rewrites
  und Einstellungen — passt sich an, sodass nichts abgeschnitten wird oder
  seitlich übersteht. Am Computer bleibt die Ansicht unverändert.

## [0.1.23] - 2026-11-02

- Neu: **beim Erst-Start aus einer Sicherung wiederherstellen.** Der
  Einrichtungs-Assistent fragt jetzt auf dem allerersten Bildschirm, ob du
  JustDNS neu aufsetzen oder eine Sicherung einspielen willst. Beim
  Wiederherstellen legst du zuerst dein Login an (eine Sicherung enthält nie
  eins) und spielst dann Einstellungen, Listen und Rewrites in einem Schritt aus
  der Datei zurück — ideal für einen neuen Server, eine Neuinstallation oder
  einen Umzug.

## [0.1.22] - 2026-11-02

- Neu: **wähle, womit eine geblockte Domain beantwortet wird.** Unter
  Einstellungen → Schutz gibt es jetzt „Antwort auf geblockte Domains“ mit der
  Wahl zwischen einer Null-IP (`0.0.0.0` / `::`) und NXDOMAIN. **Neuer Standard
  ist die Null-IP** — wie bei AdGuard —, sodass eine geblockte Werbe- oder
  Telemetrie-Adresse sofort ins Leere läuft und Apps weitermachen. Das behebt
  Hänger, die manche Video-Player (zum Beispiel YouTube) mit NXDOMAIN hatten, wo
  der Player die gescheiterte Anfrage wiederholte. Du kannst jederzeit auf
  NXDOMAIN zurückstellen.

## [0.1.21] - 2026-11-02

- Neu: **Einrichtung sichern und wiederherstellen.** Unter Einstellungen →
  Sichern & Wiederherstellen lädst du jetzt deine gesamte Konfiguration als eine
  Datei herunter — deine Einstellungen, deine Allow-/Block-Einträge samt
  Notizen, deine abonnierten Listen und deine Rewrites — und stellst sie später
  oder auf einem neuen Server wieder her. Das Wiederherstellen ersetzt deine
  aktuelle Einrichtung und greift sofort. Das Anfrage-Protokoll und dein Login
  sind nicht Teil der Datei.

## [0.1.20] - 2026-11-02

- Der Punkt neben „Schutz aktiv" zeigt jetzt für alle ein sanftes Lebenszeichen.
  Mit aktivierter „Reduzierter Bewegung" siehst du statt des expandierenden Rings
  ein weiches Auf- und Abblenden — der Punkt wirkt lebendig, ganz ohne große
  Bewegung.

## [0.1.19] - 2026-11-01

- Behoben: **Deine DNS-Rewrites überstehen jetzt Updates und Neustarts.** Sie
  werden zusammen mit deinen übrigen Einstellungen auf dem Daten-Volume
  gespeichert, statt im App-Image, wo ein Update sie verlieren konnte. Ab jetzt
  angelegte Rewrites bleiben sicher erhalten.

## [0.1.18] - 2026-11-01

- Neu: **Notizen zu deinen Allow- und Block-Einträgen.** Füge jeder Domain, die
  du erlaubst oder sperrst, eine optionale Notiz hinzu — eine Erinnerung, warum
  sie dort steht, etwa „mein eigenes NAS“ oder „Smart-TV-Telemetrie“. Die Notiz
  erscheint unter dem Namen und lässt sich jederzeit ändern oder entfernen; sie
  ist nie Pflicht und ändert nichts an der Auflösung.
- Deine eigenen Allow- und Block-Einträge heben sich jetzt deutlicher vom Rest
  der Karte ab, sodass ein von Hand hinzugefügter Name leicht zu erkennen ist.
- Rewrites: Beim Löschen eines Rewrites fragt JustDNS jetzt zuerst nach, damit
  nichts aus Versehen verschwindet.
- Rewrites: Bearbeite einen Rewrite direkt in seiner Zeile, statt dass sich das
  Formular oben wieder füllt.
- Rewrites: Die Ziel-Adressen stehen jetzt sauber untereinander in Spalten, so
  ist auch eine längere Liste gut zu lesen.
- In der Übersicht pulsiert der Punkt neben „Schutz aktiv“ sanft, sodass du auf
  einen Blick siehst, dass er aktiv ist.

## [0.1.17] - 2026-11-01

- Neu: **Einrichtungs-Assistent.** Beim allerersten Start führt dich JustDNS
  jetzt Schritt für Schritt durch die Einrichtung: Administratorkonto und Name
  der Instanz, gewünschte Schutz-Stärke (Aus/Minimal/Standard/Extrem, jeweils mit
  Erklärung und Hinweis zum Fehlalarm-Risiko), Resolver-Profil und Aufbewahrung
  der Protokolle.
- Neu: **Schutz-Stärke als eine Einstellung.** Unter Einstellungen → Schutz
  wählst du die Stufe mit einem Schalter; sie setzt die passenden Sperrlisten
  automatisch. Stellst du einzelne Listen von Hand um, steht die Stufe auf
  „Eigen“.
- Neu: **Name der Instanz.** Gib deiner JustDNS-Installation einen Namen, der
  oben in der Leiste erscheint — praktisch, wenn du mehrere betreibst.

## [0.1.16] - 2026-11-01

- Neu: **Eigene Resolver.** Unter Einstellungen → Upstream-Resolver kannst du
  jetzt die Server der Profile durch deine eigene Liste ersetzen. Pro Eintrag
  gibst du eine IP-Adresse und die Übertragungsart an — Klartext, DNS over TLS
  oder DNS over HTTPS — und bei den verschlüsselten Varianten den Servernamen.
  Die Änderung greift sofort, ganz ohne Neustart; solange noch kein gültiger
  Eintrag vorhanden ist, bleiben die Profil-Server aktiv.

## [0.1.15] - 2026-11-01

- Neu: **Geschwindigkeitsprofile.** Unter Einstellungen → Upstream-Resolver
  wählst du mit einem Schalter zwischen „Privatsphäre“, „Ausgewogen“ und
  „Tempo“. Jedes Profil nutzt passende Resolver — die dir gleich darunter
  angezeigt werden — und legt fest, wie eifrig Antworten zwischengespeichert und
  im Voraus erneuert werden: von datenschutzfreundlich bis besonders schnell.
- Änderungen an Profil, Verschlüsselung und Auswahlmodus greifen jetzt sofort,
  ganz ohne Neustart.

## [0.1.14] - 2026-11-01

- Die obere Menüleiste bricht nicht mehr in eine zweite Zeile um und wirkt
  aufgeräumter — auch auf Deutsch, wo die Beschriftungen länger sind.

## [0.1.13] - 2026-11-01

- Die gesamte Oberfläche gibt es jetzt auf **Deutsch und Englisch**. Ein
  DE/EN-Schalter oben in der Leiste wechselt die Sprache sofort, und deine Wahl
  bleibt beim nächsten Öffnen erhalten.

## [0.1.12] - 2026-11-01

- **Schnellere Antworten.** Häufig genutzte Seiten werden im Hintergrund schon
  aufgefrischt, bevor ihr Eintrag abläuft — so bekommst du durchgehend sofortige
  Antworten statt ab und zu einer langsamen. Sind deine DNS-Anbieter kurz nicht
  erreichbar, antwortet JustDNS weiter aus den letzten Ergebnissen, damit das
  Surfen nicht stockt.

## [0.1.11] - 2026-11-01

- Das Protokoll hebt jetzt die Namen hervor, die du selbst umleitest, und zeigt
  zu jeder Anfrage die aufgelöste IP-Adresse — so siehst du auf einen Blick,
  wohin ein Gerät tatsächlich geschickt wurde.

## [0.1.10] - 2026-11-01

- Umleitungen lassen sich jetzt bearbeiten: umbenennen, mehrere Namen auf
  dieselbe Adresse zeigen lassen und einzelne abschalten, ohne sie zu löschen.
- Ein neuer Knopf „DNS-Cache leeren" unter Einstellungen sorgt dafür, dass eine
  geänderte Adresse oder eine neue Umleitung sofort greift.

## [0.1.9] - 2026-11-01

- Neu: „Sichere Suche erzwingen". Eingeschaltet halten Google, Bing, YouTube und
  DuckDuckGo für alle Geräte im Netzwerk ihren jugendsicheren Modus.

## [0.1.8] - 2026-11-01

- Du kannst einem Namen jetzt eine eigene feste Adresse geben — etwa um ein Gerät
  zu Hause über einen gut merkbaren Namen wie `nas.home` statt über seine IP zu
  erreichen.

## [0.1.7] - 2026-11-01

- Wird etwas geblockt, nennen die Anfrage-Details jetzt die genaue Liste, aus der
  die Sperre stammt — so erkennst du, warum sie gestoppt wurde.

## [0.1.6] - 2026-11-01

- Die Felder für Erlauben und Blockieren erklären jetzt, dass ein Eintrag auch
  seine Subdomains abdeckt — so ist klarer, was ein einzelner Eintrag erfasst.

## [0.1.5] - 2026-11-01

- Der Bereich „Listen" heißt jetzt „Block/Allow", und deine eigenen Erlaub- und
  Blockeinträge liegen zusammen auf einer Seite.

## [0.1.4] - 2026-11-01

- Der Listen-Bereich ist in übersichtliche Unterseiten aufgeteilt, die du über
  ein Menü erreichst — so wird keine Seite zu lang.

## [0.1.3] - 2026-11-01

- Deine per URL hinzugefügten Listen sitzen jetzt in einem aufgeräumten,
  aufklappbaren Abschnitt.

## [0.1.2] - 2026-11-01

- Der Katalog der fertigen Listen hat jetzt einen Kategorie-Filter, mit dem du
  schnell Listen für Werbung, Sicherheit, Telemetrie und mehr findest.

## [0.1.1] - 2026-11-01

- Bestimme selbst, was gefiltert wird: eigene Immer-erlauben- und
  Immer-blockieren-Listen führen, Listen per URL abonnieren und kuratierte
  fertige Listen mit einem Klick aktivieren.

## [0.1.0] - 2026-11-01

- Erste Version. JustDNS filtert Werbung und Schadsoftware für jedes Gerät im
  Netzwerk, mit:
  - einem Übersichts-Dashboard mit Schutzstatus, aufgelösten und geblockten
    Anfragen, aktiven Geräten und einem 24-Stunden-Aktivitätsverlauf;
  - einem Live-Protokoll, das du nach Domain oder Gerät durchsuchen kannst;
  - Einstellungen, um den Schutz an- oder auszuschalten, die Nutzung der
    Upstream-Anbieter zu wählen und zu entscheiden, ob Antworten verschlüsselt
    werden;
  - einer geführten Ersteinrichtung, die dein Administrator-Login anlegt.
