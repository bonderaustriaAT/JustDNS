# JustZone

*Eine englische Fassung dieser Anleitung liegt in [justzone.md](justzone.md).*

JustZone gibt dir eigene Zonen im Heimnetz, etwa `home.example` oder `home.arpa`. JustDNS
beantwortet die Namen darin selbst. Anders als ein [DNS-Rewrite](rewrites.de.md), der genau
einen Namen kennt, kann eine Zone mehr:

| Was | Beispiel |
|---|---|
| **Wildcard** | `*.home.example` zeigt auf den Reverse Proxy, jede Subdomain landet dort |
| **TTL je Eintrag** | `nas` mit 300 Sekunden, alles andere mit dem Standard der Zone |
| **CNAME** | `cloud.home.example` zeigt auf `mein.dyndns.org` |
| **Unbekannte Namen** | je Zone weiterreichen oder mit NXDOMAIN beantworten |

## Einschalten

Schalte das Modul unter **Module → Übersicht** auf der Karte **JustZone** ein. Danach
erscheint die Seite **JustZone** unter **Geräte**. Zonen anlegen und ändern dürfen nur Admins,
alle anderen sehen sie nur. Solange das Modul aus ist, beantwortet keine Zone etwas.

## Zone anlegen

Oben auf der Seite öffnet **Zone anlegen** ein Feld für den Zonennamen, zum Beispiel
`home.example`. Die neue Zone erscheint als Karte darunter. Jede Karte lässt sich auf- und
zuklappen. Im Kopf stehen:

- **Standard-TTL**: gilt für jeden Eintrag ohne eigene TTL. Neue Zonen starten mit 60
  Sekunden, erlaubt sind 0 bis 86400.
- **weiterreichen / gibt es nicht**: was mit einem Namen der Zone ohne Eintrag passiert.
  *weiterreichen* (Standard) schickt ihn den normalen Weg über Conditional Forwarding, Filter
  und Upstream. *gibt es nicht* antwortet mit NXDOMAIN, ohne Upstream.
- der Schalter für die ganze Zone und das Löschen.

Die Namen `justdns` und alles darunter sind für JustHome und JustPort reserviert.

## Einträge

Unten in jeder Zone steht das Feld für einen neuen Eintrag:

- **Name**: relativ zur Zone. `nas` wird zu `nas.home.example`, `@` steht für die Zone selbst,
  `*` für jede Subdomain, `*.apps` für jeden Namen unter `apps.home.example`. Darunter zeigt
  die Seite den vollen Namen.
- **Ziel**: eine oder mehrere IP-Adressen (IPv4 beantwortet A, IPv6 beantwortet AAAA), dazu
  oder stattdessen [Adressobjekte](rewrites.de.md) als Chips. Ein einzelner Name statt einer
  IP wird ein CNAME.
- **TTL**: leer lassen für den Standard der Zone.
- **Weiterreichen**: der Chip bei **Antwort** macht aus dem Eintrag eine Ausnahme. Die Zone
  beantwortet diesen Namen nicht, er geht den normalen Weg mit Conditional Forwarding,
  Blocklisten und den Upstream-Servern. Ziel und TTL entfallen. Typisch: `*` zeigt auf den
  eigenen Server, `mail` soll aber die öffentliche Adresse vom Upstream-Server bekommen.

Jeden Namen gibt es in einer Zone nur einmal. Ein CNAME steht immer allein und nie auf `@`.
Kreise wie `a` zeigt auf `b`, `b` zeigt auf `a` lehnt JustDNS beim Speichern ab, ebenso Ketten
mit mehr als 8 Schritten.

## Welcher Eintrag antwortet

1. Ein eigener DNS-Rewrite und die Namen von JustHome und JustPort gehen immer vor. Ein
   Rewrite eignet sich so auch als Ausnahme unter einer Wildcard. Verdeckt ein Rewrite einen
   Eintrag, zeigt die Zone einen Hinweis.
2. Liegt ein Name in mehreren Zonen, hat die längste Vorrang (`lab.home.example` vor
   `home.example`). Steht die innere Zone auf *weiterreichen*, geht ein Name ohne Eintrag dort
   den normalen Weg und fällt nicht auf eine Wildcard der äußeren Zone zurück.
3. In der Zone hat der exakte Eintrag Vorrang vor jeder Wildcard, eine längere Wildcard vor einer
   kürzeren. Das gilt auch für **Weiterreichen**: `mail` als Weiterreichen schlägt `*`, ein
   Weiterreichen auf `*.cdn` nimmt alle Namen unter `cdn` aus.
4. `*.home.example` trifft nur Subdomains, nicht `home.example` selbst. Dafür gibt es `@`.
   Eine Wildcard trifft auch Namen unter einem bestehenden Eintrag, also `x.nas.home.example`
   trotz `nas`.
5. Hat der Eintrag den gefragten Typ nicht (etwa AAAA bei einer reinen IPv4-Adresse oder TXT),
   antwortet JustDNS leer mit NOERROR (NODATA). Der Name gehört trotzdem der Zone. Ist IPv6 in
   JustDNS aus, bleiben AAAA-Antworten ebenfalls leer.
6. Die Zone selbst und Namen zwischen Zone und Eintrag (`apps.home.example` bei einem Eintrag
   `web.apps`) antworten ebenfalls mit NODATA, nie mit NXDOMAIN.

Das Feld **Name testen** oben zeigt für einen beliebigen Namen, wer antwortet: ein Rewrite,
welcher Eintrag welcher Zone, welcher Eintrag weiterreicht, NODATA, NXDOMAIN oder der normale
Weg.

## CNAME und Filter

Zeigt ein CNAME auf einen Namen in einer anderen Zone oder einen Rewrite, beantwortet JustDNS
die ganze Kette selbst. Liegt das Ziel draußen, fragt JustDNS den Upstream-Server, beachtet dabei
Conditional Forwarding und den Cache, aber **keine Blocklisten und keinen Response-IP-Filter**.
Deine eigenen Einträge gelten als vertraut. Die Zeile trägt dafür die Marke **ungefiltert**.
Das gilt auch, wenn das Ziel ein Eintrag mit Weiterreichen ist.

Im [Anfrage-Protokoll](query-log.de.md) zeigt der Entscheidungsweg bei solchen Antworten den
Eintrag, etwa `JustZone: *.home.example` oder `JustZone: cloud.home.example → mein.dyndns.org`.

## Adressobjekte

Einträge können auf Adressobjekte der DNS-Rewrites zeigen. Änderst du die IPs eines Objekts,
antworten alle Einträge sofort mit den neuen Adressen. Benennst du ein Objekt um, ziehen die
Zonen mit. Ein Objekt, das eine Zone noch nutzt, lässt sich nicht löschen.

## Zuletzt verwendet

Die Tabelle zeigt für jeden Eintrag, wann eine DNS-Anfrage ihn zuletzt getroffen hat. Neu
angelegte Einträge zeigen *nie*, bis die erste Anfrage eintrifft. Der Zeitstempel wird alle
fünf Minuten und beim Herunterfahren gespeichert und überlebt einen Neustart.

## Zertifikat

Jeder Eintrag kann ein Zertifikat verknüpfen, genau wie ein
[DNS-Rewrite](rewrites.de.md#zertifikat-verknüpfen): kein Zertifikat, ein bestehendes oder ein
neues über JustACME. Geprüft wird gegen den vollen Namen des Eintrags, bei einem `*`-Eintrag
also gegen die Wildcard. Die Zeile zeigt den Zustand mit einem Schloss.

## Cluster und Backup

Die Zonen gelten auf allen Nodes eines [Clusters](high-availability.de.md), jede Zone wird
einzeln synchronisiert. Sie liegen in `zones.json` im Datenverzeichnis (änderbar mit
`JUSTDNS_ZONES_PATH`) und sind Teil des [Backups](backup.de.md). Ein älteres Backup ohne
Zonen lässt die vorhandenen Zonen beim Einspielen unverändert. Beim Update ist nichts zu tun:
ohne Datei gibt es keine Zonen.

Im Cluster zuerst alle Nodes aktualisieren, dann das Modul einschalten. Ältere Nodes reichen
die Zonen nur durch und beantworten sie nicht.
Einträge mit Weiterreichen kennen erst Nodes ab dieser Version. Eine Zone mit so einem Eintrag
kann ein älterer Node nicht lesen, daher vor dem ersten Weiterreichen alle Nodes aktualisieren.
