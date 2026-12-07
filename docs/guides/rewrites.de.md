# DNS-Rewrites & Adress-Objekte

*Eine englische Fassung dieser Anleitung liegt in [rewrites.md](rewrites.md).*

Ein **Rewrite** sagt JustDNS, einen Namen selbst zu beantworten — aus einer festen
Adresse, die du wählst — statt das Internet zu fragen. So zeigst du eigene Namen auf
eigene Geräte — `nas.home` → `192.168.20.5`, `blog.home` → dein Reverse-Proxy —
sodass sie überall im Netzwerk funktionieren, ohne auf jedem Gerät Dateien zu
bearbeiten. Öffne die Seite **DNS-Rewrites**.

## Ein Rewrite anlegen

1. Gib einen oder mehrere **Namen** ein, die dieselbe Antwort teilen sollen (z. B.
   `nas.home`), getrennt durch Leerzeichen oder Kommas.
2. Gib eine oder mehrere **IP-Adressen** ein und/oder wähle ein oder mehrere
   [Adressobjekte](#adress-objekte-wiederverwendbare-adressen). IPv4-Adressen werden
   zu **A**-Records, IPv6 zu **AAAA**.
3. Klick **Speichern**.

Ein Name besteht aus Labels mit ASCII-Buchstaben, Ziffern und Bindestrichen (kein
Bindestrich am Anfang oder Ende, bis zu 63 Zeichen je Label, 253 insgesamt). Ein
einzelnes Label wie `router` geht für kurze LAN-Namen. Namen mit Umlauten werden nicht
umgewandelt: trag ihre Punycode-Form ein (`xn--…`).

Ab jetzt bekommt jeder im Netzwerk, der diesen Namen abfragt, deine Adresse — sofort
von JustDNS beantwortet.

- Ein Rewrite kann **ausgeschaltet** werden, ohne es zu löschen — es bleibt in der
  Liste, wird aber nicht mehr lokal beantwortet.
- Du kannst ein Rewrite jederzeit **umbenennen** oder seine Adressen ändern.

## Adress-Objekte (wiederverwendbare Adressen)

Wird dieselbe Adresse von vielen Namen genutzt — etwa dein Reverse-Proxy auf
`192.168.20.9` bedient zehn Hostnamen — willst du diese Adresse nicht zehnmal
eintippen. Ein **Adress-Objekt** gibt der Adresse einen eigenen Namen:

1. Lege unter **Adressobjekte** eines an, z. B. `reverse-proxy` = `192.168.20.9`. Der
   Name eines Objekts ist ein einzelnes Label (Buchstaben, Ziffern, Bindestriche,
   keine Punkte); es darf mehrere IPv4- und IPv6-Adressen enthalten.
2. Zeige ein Rewrite beim Anlegen auf das **Objekt**, statt die Adresse zu tippen.
3. Ändere die Adresse des Objekts einmal, und **jedes Rewrite, das es nutzt,
   aktualisiert sich automatisch**.

Ein Adress-Objekt, das noch von einem Rewrite genutzt wird, lässt sich nicht löschen
— JustDNS sagt dir, welches Rewrite noch darauf zeigt, sodass nie ein Rewrite ins
Leere läuft.

## Zertifikat verknüpfen

Beim Anlegen oder Bearbeiten eines Rewrites wählst du unter **Zertifikat**, welches
Zertifikat zum Dienst hinter dem Namen gehört:

- **Kein Zertifikat** (Standard).
- **Ein bestehendes**: gespeicherte Zertifikate und solche von [JustACME](justacme.de.md).
  Oben stehen die, die zum Namen passen, auch über eine Wildcard wie `*.example.com`.
  Passt eines nicht, weist der Dialog darauf hin.
- **Neues Zertifikat anfordern**: legt in JustACME ein Zertifikat für die Namen an und holt
  es sofort per DNS-01. Deckt ein vorhandenes JustACME-Zertifikat die Namen schon ab, wird es
  wiederverwendet. Die Option gibt es nur, wenn JustACME an ist, ein DNS-Anbieter mit API-Token
  hinterlegt ist und du Admin bist. Bei mehreren Anbietern wählst du einen aus.

Öffentliche CAs stellen nur für echte Domains aus. Für Namen wie `nas.home.lan`,
`nas.fritz.box` oder `router.home.arpa` gibt es deshalb kein neues Zertifikat. Der übliche Weg ist ein Name unter
deiner eigenen Domain, etwa `nas.example.com`, den das Rewrite im LAN auf die interne Adresse
zeigt.

Auswahl und Schloss sehen Editoren und Admins. In der Liste zeigt ein Schloss den Zustand:
grün gültig, gelb läuft innerhalb von 30 Tagen ab, wird noch angefordert oder deckt den Namen
nicht ab, rot abgelaufen, fehlgeschlagen oder nicht mehr vorhanden.

Das Zertifikat ändert die DNS-Antwort nicht. JustDNS hält es aktuell, auf das Zielgerät
kommt es aber nicht von selbst. Ein verknüpftes Zertifikat lässt sich weder unter
[Zertifikate](certificates.de.md) noch in JustACME löschen, solange ein Rewrite darauf zeigt.

Im [Cluster](high-availability.de.md) gilt die Verknüpfung auf allen Nodes. Eine Node mit älterer
Version zeigt sie nicht an, reicht sie aber bei der Synchronisierung unverändert weiter.

## Gut zu wissen

- Rewrites und Adress-Objekte sind Teil deines [Backups](backup.de.md).
- Ein Rewrite beantwortet den exakten Namen (und ist eine lokale Antwort, also
  schnell und verlässt nie dein Netzwerk).
- Ein Rewrite hat Vorrang vor jedem Block: Blocklisten, Dienste, Zeitpläne,
  Phishing-Schutz und die Fehlersuch-Pause berühren es nie.
- Für Wildcards, TTL je Eintrag oder CNAME gibt es das Modul [JustZone](justzone.de.md).
  Ein Rewrite geht jeder Zone vor und eignet sich so als Ausnahme unter einer Wildcard.

---

## Für die technisch Neugierigen

Rewrites laufen **zuerst** in der Anfrage-Kette — vor Safe Search, vor der Filterung,
vor dem Cache. Ein treffendes Rewrite wird lokal beantwortet und die Anfrage geht nie
nach draußen. Weil es vor der Filterung läuft, ist ein Rewrite bewusst global: es ist
für jedes Gerät gleich (es gibt kein Rewrite pro Gerät). Ein Rewrite trifft den
**exakten** Namen; es nutzt keine Subdomain-Wildcards wie Block- und Freigabe-Einträge.
Das Rewrite besitzt den Namen für jeden Record-Typ: eine `A`-Anfrage bekommt die
IPv4-Adressen, eine `AAAA`-Anfrage die IPv6-Adressen (nur solange IPv6 an ist), und
jeder andere Typ oder eine Adressfamilie ohne Adresse bekommt eine leere Antwort
(NOERROR ohne Records), statt nach draußen zu gehen.

Adressobjekte werden in die konkrete Adressmenge jedes Rewrites aufgelöst, sobald die
Live-Tabelle neu gebaut wird (bei jeder Änderung an einem Rewrite oder Objekt), sodass
das Bearbeiten eines Objekts ohne Duplikate auf jedes referenzierende Rewrite
durchschlägt. Ein Rewrite antwortet mit seinen eigenen Adressen plus denen jedes
Objekts, auf das es zeigt. Die Referenz wird beim Speichern geprüft, du
kannst ein Rewrite nicht auf ein nicht existierendes Objekt zeigen lassen und kein
Objekt löschen, das ein Rewrite noch referenziert. Alles liegt in `rewrites.json` auf
dem `/data`-Volume.
