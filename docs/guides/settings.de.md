# Einstellungen

*Eine englische Fassung dieser Anleitung liegt in [settings.md](settings.md).*

Auf der Seite **Einstellungen** legst du JustDNS' globales Verhalten fest — die Basis,
die für dein ganzes Netzwerk gilt. (Für Ausnahmen pro Gerät oder Gruppe siehe
[Richtlinien](policies.de.md).) Änderungen werden einen Moment nach der Eingabe
automatisch gespeichert, auf Basis der zuletzt gespeicherten Einstellungen; gesendet
wird nur, was du geändert hast, sodass ein Speichern nie andere Einstellungen
zurücksetzt.

Links liegt die Kategorienliste, gruppiert in **Allgemein** und **DNS**,
darüber ein Suchfeld. Unten in der Liste sitzt der Schalter **Expertenmodus** (eine
Einstellung pro Browser): Er blendet die technischen Kategorien **Verschlüsselung**,
**Netzwerk**, **Cache** und **Protokollierung** ein, dazu den **Auswahlmodus** der
Upstream-Server.

## Schutz

*Was für alle Geräte im Netzwerk gefiltert wird.*

- **Name dieser Node**: eine Beschriftung oben in der Leiste, praktisch, wenn du
  mehr als ein JustDNS betreibst. Nur Anzeige; wirkt sich nicht auf die Filterung aus.
  Standard: JustDNS.
- **Zeitzone für Zeitpläne**: die Zeitzone, in der die Fenster der
  [Zeitpläne](schedules.de.md) ausgewertet werden. Standard: UTC.
- **Sichere Suche erzwingen**: Google, YouTube, Bing und DuckDuckGo netzweit auf ihre
  gefilterten Endpunkte zwingen. Standardmäßig aus.
- **CNAME-Cloaking entlarven**: eine Anfrage blocken, wenn der Name selbst erlaubt
  ist, sein CNAME-Ziel aber auf einer hinterlegten Blockliste steht (eigene Liste oder
  Abo). Manche Tracker verstecken sich auf einer scheinbar erstpartei-eigenen
  Subdomain (zum Beispiel `metrics.shop.com`), deren CNAME auf den Tracker zeigt. Der
  angefragte Name steht auf keiner Blockliste und rutscht durch, das schließt diese
  Lücke. Ohne Blockliste passiert nichts. Standardmäßig an. Es prüft nur die
  Records, die eine Antwort ohnehin mitbringt, und verursacht so keine zusätzliche
  Anfrage.
- **Antwort auf geblockte Domains**: womit ein geblockter Name beantwortet wird:
  - **Null-IP (0.0.0.0)** (`0.0.0.0` / `::`): der Standard; das Gerät bekommt eine
    tote Adresse.
  - **NXDOMAIN**: dem Gerät wird gesagt, der Name existiere nicht.

  Für die meisten Setups ist Null-IP passend; wann NXDOMAIN hilft, steht im
  technischen Hinweis.

> Geblockt wird nur über hinterlegte Listen, ohne Liste wird alles aufgelöst. Deine
> Blocklisten und Feed-Abos stehen unter [Listen](lists.de.md).

## Modul-Webserver

Der gemeinsame Webserver auf Port 80 und 443, über den [JustHome](justhome.de.md) seine
Seiten und [JustPort](justport.de.md) seinen Reverse-Proxy ausliefert.

- **IPv4 dieser Node** und **IPv6 dieser Node**: die Adresse, mit der diese Node ihre
  Modul-Namen beantwortet. Wird beim Einrichten selbst erkannt; eintragen musst du sie
  nur, wenn die Node mehrere Netzwerkkarten hat oder hinter Docker liegt.
- **Hinter eigenem Reverse-Proxy**: diese Node liefert dann nur HTTP aus und vertraut den
  Headern `X-Forwarded-Host` und `X-Forwarded-For`. Nur einschalten, wenn wirklich ein
  Proxy davor steht.
- **Zertifikat**: welches Zertifikat aus dem [Speicher](certificates.de.md) auf Port 443
  ausgeliefert wird. Ohne Auswahl nimmt JustDNS das Standard-Zertifikat.

Im Cluster bleibt die Adresse je Node lokal, die Zertifikatsauswahl wird geteilt.

## Backup & Wiederherstellung

**Backup herunterladen** speichert die ganze Konfiguration in eine verschlüsselte
Datei, **Aus Backup wiederherstellen** holt eine zurück, und **Automatisches
Backup** kopiert Backups nach Zeitplan auf eine Freigabe. Siehe
[Backup & Wiederherstellung](backup.de.md).

## Benachrichtigungen

**Benachrichtigungen senden** schickt Webhook-Benachrichtigungen (generisches JSON, ntfy, Slack,
Discord oder Telegram) bei **Node ausgefallen / wieder da**, **Update verfügbar**,
**Zertifikat läuft bald ab**, **Geräte-Traffic-Spike** und **Beobachtetes Land/Netz
kontaktiert**. Siehe [Benachrichtigungen](notifications.de.md).

## Module

Die Schalter für alle Module liegen im eigenen Reiter **Module → Übersicht** (nur Admins). Darunter erscheinen die Seiten der eingeschalteten Just*-Module (JustHome, JustPort, JustZone, JustConnect, JustACME). Ein Schalter speichert sofort.

Zuschaltbare Funktionspakete, die ruhen, bis du sie einschaltest. Das Modul
**Privatsphäre** macht geräteübergreifende Tracking-Profile sichtbar und kann
DNS-Rauschen gegen Profiling erzeugen; eingeschaltet verlinkt es auf seine Seite.
Siehe [Privacy-Dashboard](privacy-trackers.de.md). Das Modul **Conditional Forwarding** leitet Zonen und Netze an eigene DNS-Server weiter; eingeschaltet erscheint seine Seite im Menü. Siehe [Conditional Forwarding](conditional-forwarding.de.md). Das Modul **JustHome** baut Startseiten fürs Heimnetz unter eigener Adresse. Siehe [JustHome](justhome.de.md). Das Modul **JustPort** gibt Diensten im Heimnetz kurze Namen wie `kino.justdns` statt IP und Port. Siehe [JustPort](justport.de.md). Das Modul **JustZone** beantwortet eigene Zonen mit Wildcards, TTL je Eintrag und CNAME. Siehe [JustZone](justzone.de.md). Das Modul **JustACME** holt Zertifikate von Let's Encrypt oder ZeroSSL per DNS-01 und erneuert sie, Auto-Erneuern pro Zertifikat schaltbar. Siehe [JustACME](justacme.de.md).

## Upstream-Server

- **Selbst auflösen**: **Rekursiv auflösen** fragt die Root-Server und die zuständigen
  Nameserver selbst, statt an Upstream-Server weiterzuleiten. **Bei Fehlern auf
  Upstream-Server ausweichen** (standardmäßig aus) lässt die Upstream-Server unten einspringen, wenn
  die eigene Auflösung scheitert. Siehe [Rekursive Auflösung](recursive-dns.de.md).
- **Eigene Upstream-Server verwenden**: schalte dies an, um eigene Upstream-Server statt der
  Profil-Server zu nutzen. Jeder Eintrag hat eine Übertragungsart (Klartext-DNS,
  DNS-over-TLS (DoT) oder DNS-over-HTTPS (DoH)):
  - **Klartext**: IP-Adresse, z. B. `9.9.9.9`.
  - **DoT**: Hostname, optional mit Port, z. B. `dns.quad9.net` oder
    `dns.example.net:8853`.
  - **DoH**: URL samt Pfad, z. B. `https://dns.quad9.net/dns-query` oder
    `https://dns.example.net/eigener-pfad`. Ohne Pfad gilt `/dns-query`.

  Bei DoT und DoH ist die IP optional. Fehlt sie, löst JustDNS den Hostnamen selbst
  auf (Bootstrap), über die Profil-Server bzw. `JUSTDNS_UPSTREAMS`, nie über den
  eingetragenen Server selbst. Die Adressen werden alle 30 Minuten und bei jeder
  Änderung neu geprüft, pro Hostname werden bis zu zwei IPs genutzt (IPv6 nur, wenn es keine IPv4 gibt). Solange ein
  Hostname noch nicht aufgelöst ist, wird der Eintrag übersprungen; ist gar kein
  Eintrag nutzbar, bleiben die Profil-Server aktiv. **Testen** funktioniert auch
  ohne IP.
- **Geschwindigkeitsprofil** (sichtbar, solange eigene Upstream-Server aus sind): ein
  Schalter, der Datenschutz gegen Tempo abwägt: **Privatsphäre**, **Ausgewogen**
  (empfohlen) oder **Tempo**. Es wählt die Upstream-Server und wie eifrig Antworten gecacht
  werden. Darunter listet **Upstream-Server in diesem Profil** die genutzten Server, markiert
  als DoT oder Klartext.
- **Auswahlmodus** (Expertenmodus): wie zwischen den konfigurierten Upstream-Servern gewählt
  wird: **Schnellste Antwort (Racing)** (Standard), **Der Reihe nach (Fallback)**,
  **Lastverteilt** oder **Regelbasiert**. Lass ihn auf dem Standard, außer du weißt,
  dass du etwas anderes willst.

## Verschlüsselung

*Expertenmodus.* Zwei Gruppen:

- **Deine Geräte → JustDNS**: deine Geräte erreichen JustDNS über
  **DNS-over-TLS (DoT)** und **DNS-over-HTTPS (DoH)**, mit **Hostname** und je einem
  Zertifikat. Siehe [Verschlüsseltes Client-DNS](encrypted-dns.de.md).
- **JustDNS → Upstream-Server**: **Upstream verschlüsseln** spricht mit deinen
  Upstream-Servern über DNS-over-TLS statt Klartext-DNS, sodass deine Anfragen unterwegs
  privat sind. Standardmäßig an.

## Netzwerk

*Expertenmodus.*

- **Nur private Netzwerke**: DNS-Anfragen von öffentlichen IP-Adressen mit REFUSED
  abweisen. Aktiviert beantwortet JustDNS nur Anfragen aus privaten Bereichen
  (10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16, Loopback, Link-Local, IPv6-ULA).
  Verhindert den Missbrauch als offener Resolver und ist in der EU vorgeschrieben,
  wenn der DNS-Port aus dem Internet erreichbar ist. Bei einer Neuinstallation an.
  Eine bestehende Installation behält ihre Einstellung, ein absichtlich öffentlicher
  Resolver fällt durch ein Update also nicht aus.
- **IPv6 empfangen**: bindet alle Listener auf `[::]` (Dual-Stack) statt
  `0.0.0.0`, sodass reine IPv6-Geräte JustDNS direkt erreichen. Der Container
  muss über IPv6 erreichbar sein. Die Standard-Compose-Datei nutzt
  `network_mode: host`, das deckt das ab. Neustart nötig.
  Explizite `JUSTDNS_*_LISTEN`-Umgebungsvariablen haben Vorrang.
- **IPv6 (AAAA-Antworten)**: ob JustDNS AAAA-(IPv6-)Anfragen beantwortet.
  Standardmäßig aus, Geräte nutzen dann IPv4.
- **Metrics-Token (Prometheus)**: das Token, das `GET /metrics` einschaltet. Siehe
  [Prometheus-Metriken](metrics.de.md).

## Cache

*Expertenmodus.*

- **TTL geblockter Antworten**: wie lange Geräte eine Block-Antwort zwischenspeichern,
  Vorgabe 10 Sekunden, erlaubt 0 bis 3600. Gilt für 0.0.0.0 bzw. ::, NXDOMAIN und
  leere Antworten (NODATA). Leere Antworten und NXDOMAIN
  tragen einen SOA-Eintrag mit diesem Wert als Minimum, damit auch sie nicht länger
  gecacht werden. Kurz heißt: Eine Freigabe oder Pause greift auf den Geräten fast
  sofort.
- **DNS-Cache-Größe**: wie viel Arbeitsspeicher der DNS-Cache belegen darf, Vorgabe
  64 MB, erlaubt 8 bis 1024 MB. Mehr Cache bedeutet weniger Upstream-Anfragen und
  schnellere Antworten, kostet aber RAM. Änderung erfordert einen Neustart. Wird
  per Umgebungsvariable `JUSTDNS_CACHE_CAPACITY` überschrieben, falls gesetzt.
- **DNS-Cache leeren**: jetzt jede gecachte Antwort verwerfen, sodass die nächste
  Anfrage pro Name frisch ist. Praktisch nach Änderungen an Listen oder Upstream-Servern.

## Protokollierung

*Expertenmodus.*

- **Anfrageprotokoll**: ob JustDNS jede Anfrage aufzeichnet (nötig für die Seite
  [Protokoll](query-log.de.md) und die Statistik). Standardmäßig an.
- **Aufbewahrung**: wie viele Tage Verlauf behalten werden (1 bis 365, Standard 7),
  bevor alte Einträge entfernt werden.
- **Aktiv-Fenster**: wie lange ein Gerät nach seiner letzten Anfrage auf der Seite
  [Geräte](devices.de.md) noch als „aktiv“ gilt (in Minuten, Standard 5).

---

## Für die technisch Neugierigen

**Block-Antwort.** Null-IP (`0.0.0.0` / `::`) gibt eine gültige-aber-tote A/AAAA-Antwort
zurück, sodass Geräte schnell scheitern, ohne Auflösungsfehler. NXDOMAIN signalisiert
„kein solcher Name“, was manche Geräte und Browser eleganter behandeln (gar kein
Verbindungsversuch), aber einige Apps zu Wiederholungen oder seltsamem Verhalten
bringen kann. Beides ist gültig; Null-IP ist der sichere Standard.

**Geschwindigkeitsprofil vs. Auswahlmodus.** Das Geschwindigkeitsprofil ist der eine
Regler, den die meisten nutzen: Es wählt einen Pool von Upstream-Servern und die
Cache-Aggressivität (Vorab-Erneuerung, Serve-Stale). Der Auswahlmodus
(`upstreamMode`) ist die feinere Steuerung, *wie* mehrere Upstream-Server genutzt werden, um
die Wette abfragen und die erste Antwort nehmen (geringste Latenz),
Failover-Reihenfolge, Ausbalancieren oder regelbasierte Auswahl. `encryptUpstream`
hebt den eingebauten Pool auf DoT; `customUpstreams` ersetzt den Pool ganz durch deine
eigenen Einträge, jeder mit eigenem Transport (Klartext / DoT / DoH), Port und
optionalem TLS-Servernamen. Eine Umgebungsvariable `JUSTDNS_UPSTREAMS` legt den Pool
stattdessen fest; das Profil stimmt dann nur noch den Cache ab.

**Der Cache.** Nur echte Upstream-Antworten werden gecacht, und sie sind
geräteunabhängig — das erlaubt den Richtlinien pro Gerät, sich einen Cache zu
teilen. Filterung, Rewriting und Safe Search laufen alle vor dem Cache, sodass ein
geblockter oder umgeschriebener Name ihn nie verunreinigt. „DNS-Cache leeren“ leert
ihn sofort; eine Änderung am Profil oder an den Upstream-Servern schreibt gecachte Einträge nicht
rückwirkend um — leere also den Cache, wenn du sofort einen sauberen Stand willst.

**Speichern.** Die Seite sammelt Änderungen einen Moment lang und sendet nur die
geänderten Felder auf Basis der zuletzt gespeicherten Einstellungen (neu gelesen, wenn
sie älter als ein paar Sekunden sind). Der Server ändert nur die Felder, die eine
Anfrage mitbringt, und behält alles andere, sodass ein Speichern aus einem Browser-Tab
keine anderswo geänderte Einstellung abschalten kann.

**Dauerhaftigkeit.** Alle Einstellungen liegen in `config.json` auf dem `/data`-Volume,
verschlüsselt mit dem Hauptschlüssel aus `/keys`, und werden beim Start geladen.
Umgebungsvariablen wie `JUSTDNS_IPV6` befüllen die Datei nur beim ersten Start.
Unbekannte Felder werden ignoriert, sodass eine von einem neueren oder älteren Build
geschriebene Konfiguration weiter lädt, so werden abgeschaffte Felder früherer
Versionen still verworfen, ohne deine Datei zu beschädigen.
