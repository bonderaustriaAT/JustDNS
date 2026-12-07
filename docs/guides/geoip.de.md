# Land und Netz der Antworten (GeoIP)

*Eine englische Fassung dieses Leitfadens ist in [geoip.md](geoip.md).*

Jedes Mal, wenn JustDNS eine Anfrage beantwortet, kennt es bereits die Adressen, zu denen
der Name aufgelöst wurde. Mit einer geladenen GeoIP-Datenbank zeigt es zusätzlich, in
**welches Land und welches Netz (ASN)** jede dieser Adressen gehört – so siehst du auf einen
Blick, dass dein Smart-TV gerade einen Namen in ein Netz in einem anderen Land aufgelöst
hat. Aus „was wurde gefragt" wird „und wohin zeigt das".

Es läuft **ausschließlich offline**: die Zuordnung kommt aus einer lokalen Datenbankdatei,
nie aus einer Anfrage bei einem Online-Dienst. Genau das ist der Sinn für ein
Privatsphäre-Werkzeug – JustDNS zeigt, wohin der Verkehr deiner Geräte geht, ohne selbst zu
einer weiteren Stelle zu werden, die mitschaut.

## Was du siehst

- **Im Protokoll** trägt jede Zeile, die zu einer öffentlichen Adresse aufgelöst hat, eine
  kleine Plakette mit Länderflagge und Netzbetreiber (zum Beispiel
  `🇺🇸 CLOUDFLARENET · AS13335`). Private Ziele (dein eigenes LAN) tragen keine. Den
  Live-Feed kannst du zudem auf Antworten einschränken, die in einem Land oder einem
  bestimmten ASN landen (dieser Filter wirkt nur auf den Live-Feed; die gespeicherte
  Historie hat keinen Geo-Index).
- **Im Privatsphäre-Dashboard** gruppiert der Abschnitt **Wohin telefonieren deine
  Geräte** die Ziele deines gesamten Netzwerks im gewählten Zeitraum nach Land und Netz –
  die aktivsten zuerst, mit einer [Weltkarte](world-map.de.md) darüber.

Am DNS-Dienst selbst ändert sich nichts, und das Protokoll wird nicht größer – Land und Netz
werden beim Lesen des Protokolls und des Dashboards ermittelt. Die Datenbankdateien werden
beim Start von JustDNS geöffnet, eine neue oder getauschte Datenbank wirkt also nach einem
Neustart; sie beschriftet dann auch ältere Protokolleinträge nach. Einen Schalter im
Dashboard gibt es nicht: Die Funktion ist an, sobald sich eine Datenbank lesen lässt.

## Die Datenbank

JustDNS liefert die **DB-IP-Lite**-Datenbanken für Land und ASN mit (lizenziert unter
[CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) von
[DB-IP](https://db-ip.com)), sodass die Funktion im Container-Image sofort ohne Einrichtung
funktioniert. Sie liegen im Image unter `/usr/share/justdns/geoip/`
(`dbip-country-lite.mmdb` und `dbip-asn-lite.mmdb`). Die Lite-Datenbanken werden monatlich
aktualisiert; ein neues Image zieht die Fassung des aktuellen Monats (oder die des
Vormonats, falls die aktuelle noch nicht veröffentlicht ist). Eine Installation ohne
Container-Image hat keine mitgelieferten Dateien und braucht die Variablen unten.

### Eigene Datenbank verwenden

Wenn du MaxMinds GeoLite2-Daten (oder eine andere `.mmdb` im MaxMind-Format) willst, zeig
JustDNS über zwei Umgebungsvariablen auf deine eigenen Dateien:

```
JUSTDNS_GEOIP_COUNTRY_DB=/pfad/zu/GeoLite2-Country.mmdb
JUSTDNS_GEOIP_ASN_DB=/pfad/zu/GeoLite2-ASN.mmdb
```

Jede Datei darf auch allein angegeben werden – eine Länderdatenbank ohne ASN-Datenbank zeigt
weiterhin Flaggen, umgekehrt weiterhin Netze. Lässt sich keine Datei lesen, bleibt die
Funktion einfach aus: das Protokoll trägt keine Plaketten und der Privatsphäre-Abschnitt
blendet sich aus. Eine Variable mit leerem Wert schaltet diese Datenbank ab.
(GeoLite2 braucht ein kostenloses MaxMind-Konto und unterliegt MaxMinds
eigener Lizenz – deshalb ist es nicht mitgeliefert.)

## Für die technisch Neugierigen

- Die Datenbanken werden im Standard-`.mmdb`-Format von MaxMind gelesen, DB-IP Lite und
  MaxMind GeoLite2 sind also austauschbar.
- Die Dateien werden per Memory-Mapping eingebunden, ihre Seiten bleiben also dateigestützt
  und das System kann sie bei Speicherdruck zurückholen; nur wenn das Mapping scheitert,
  wird eine Datei in den Speicher gelesen.
- Nachschläge werden pro Adresse im Speicher gecacht (bis zu 50.000 Adressen, dann beginnt
  der Cache von vorn); dieselben aktiven Ziele (große CDNs, deine Upstream-Server) werden einmal
  zugeordnet und sind danach gratis.
- Private, Loopback-, Link-Local-, CGNAT-, IPv6-ULA- und andere reservierte Adressen werden
  lokal erkannt und erreichen die
  Datenbank nie – sie erscheinen als lokal.
- Die Datenbankpfade sind node-lokal (sie kommen aus der Umgebung, nicht aus den
  synchronisierten Einstellungen), ein eigener Pfad auf einer Node wird also nie an den Rest
  eines Hochverfügbarkeits-Clusters verteilt.
