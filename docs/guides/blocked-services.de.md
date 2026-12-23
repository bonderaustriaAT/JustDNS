# Dienste blocken

*Eine englische Fassung dieser Anleitung liegt unter [blocked-services.md](blocked-services.md).*

Manches, was du blocken willst, ist keine einzelne Domain, sondern ein ganzes Produkt —
TikTok, YouTube, Netflix, ein Spiele-Store. Jedes davon erreicht das Internet über eine
Handvoll Domains, und es von Hand zu blocken heißt, sie alle aufzuspüren. **Dienste
blocken** nimmt dir das ab: ein kuratierter Katalog mit einem Schalter je Dienst, der
die Domains bündelt, auf die der Dienst angewiesen ist.

## Der globale Katalog

Öffne die Seite **Dienste blocken** (unter *Regeln*, nur Admin). Du bekommst je Dienst
eine Karte, gruppiert in Kategorien. Filtere nach Kategorie oder suche nach dem Namen.

Der Katalog umfasst **174 Dienste in 17 Kategorien**: soziale Netzwerke, Video, Messenger,
Gaming, Musik, Streaming, Shopping, Nachrichten, Glücksspiel, Dating, VPN, E-Mail,
Produktivität, Bildung, Krypto, Erwachsene und **KI-Dienste**. Darunter sind Facebook,
Instagram, TikTok, YouTube, Netflix, Discord, Steam und Spotify, in der Kategorie
KI-Dienste etwa ChatGPT, Claude, Gemini, Microsoft Copilot, Perplexity und Midjourney.

Legst du einen Schalter um, ist dieser Dienst standardmäßig für das **ganze Netzwerk**
geblockt, sofort. Zurückgelegt ist er wieder freigegeben. Der Zähler oben sagt dir, wie
viele Dienste global geblockt sind.

Diese Seite setzt den **globalen Standard**, die Grundlinie, die jedes Gerät erbt —
dieselbe Rolle, die [Block- & Freigabelisten](lists.de.md) für Listen spielt.

## Je Gerät, Gruppe und Zeitplan

Der globale Schalter ist selten die ganze Geschichte. Oft willst du einen Dienst überall
blocken *außer* auf dem eigenen Handy, oder für die Kinder-Gruppe, oder nur während der
Hausaufgabenzeit. Dafür sind die Schalter je Ebene da.

In den [Geräte- und Gruppen-Editoren](policies.de.md) und im [Zeitplan-Editor](schedules.de.md)
zeigt jeder Dienst dieselbe Drei-Zustand-Steuerung wie eine Blockliste:

- **Erben** — der übergeordneten Ebene folgen (globaler Standard bzw. Gruppe).
- **An** — den Dienst hier blocken, auch wenn er oben aus ist.
- **Aus** — den Dienst hier freigeben, auch wenn er oben an ist.

So kannst du TikTok global blocken und für dein eigenes Gerät auf **Aus** stellen, oder
ihn global in Ruhe lassen und mit einem [Zeitplan](schedules.de.md) für eine einzelne
Gruppe zwischen 18:00 und 20:00 Uhr auf **An** setzen.

## Gut zu wissen

- **Eine Freigabe hat immer Vorrang.** Steht eine Domain auf deiner [Freigabeliste](lists.de.md),
  wird sie erlaubt, selbst wenn ein geblockter Dienst sie fangen würde.
- Blockt ein Dienst eine Anfrage, nennt das [Anfrage-Protokoll](query-log.de.md) den
  Dienst (zum Beispiel `TikTok`) als Grund — ein Block bleibt also nie ein Rätsel.
- Welche Dienste global geblockt sind, gehört zu deinem [Backup](backup.de.md).
- Alles wirkt live auf neue Anfragen — kein Neustart.
- Dienste sind **standardmäßig aus**: Eine frische Installation blockt hier nichts, bis
  du es sagst.

## Gut zu wissen zur Abdeckung

Der Katalog zielt auf die Domains, die ein Dienst wirklich braucht, nicht auf jede, die er
je berührt hat. Das hält den Kollateralschaden klein, aber eine hartnäckige App erreicht
Inhalte womöglich noch über ein geteiltes CDN, das der Katalog in Ruhe lässt. Für eine
lückenlosen Block kombiniere den Dienst-Schalter mit einer aggressiven
Block[liste](lists.de.md).

---

## Für die technisch Neugierigen

**Ein Mechanismus, kein neuer.** Ein Dienst ist nur eine weitere Block-Quelle in der
[Policy-Engine](policies.de.md). Der Katalog ist in die Binärdatei einkompiliert
und braucht daher keinen Netzzugang. Jeder Dienst
trägt ein kleines [`DomainSet`](lists.de.md) seiner registrierbaren Wurzeln, exakt oder
per Subdomain gematcht — ein Eintrag für `tiktok.com` passt auf `tiktok.com` und jedes
`*.tiktok.com`.

**Wie ein Schalter reist.** Jeder Dienst hat eine Listen-Objekt-ID der Form `svc:<id>`
(zum Beispiel `svc:tiktok`). Der globale Schalter speichert die nackte ID in
`settings.blocked_services`; ein Schalter je Ebene schreibt die `svc:<id>`-ID in den
Policy-Delta dieser Ebene — in denselben `listsAdded`/`listsDisabled`-Kanal, den die
Blocklisten nutzen. Nichts im Policy-Editor, in der Vererbungs-Rechnung oder im
Zeitplan-Falten unterscheidet einen Dienst von einer Liste, also kommen Auflösung je Gerät,
Live-Rebuild, „Freigabe hat Vorrang" und Zeitpläne geschenkt dazu.

**Auflösungsreihenfolge.** Beim Rebuild wird jeder aktive Dienst zu einer Block-Quelle, die
mit dem Dienstnamen beschriftet und direkt nach deinen aktiven Feeds einsortiert wird (die ganze Reihenfolge steht unter
[Richtlinien](policies.de.md#für-die-technisch-neugierigen)). Die Engine prüft
weiterhin zuerst das Freigabe-Set (eine Freigabe bricht sofort ab), dann die Block-Quellen; der
erste Treffer ist der Grund, den das [Anfrage-Protokoll](query-log.de.md) festhält.

**Katalog erweitern.** Die Liste liegt in `crates/justdns-filter/src/services.rs` als
statische Tabelle von `Service { id, name, category, domains }`. Einen Dienst hinzuzufügen
ist ein Eintrag dort plus seine Domains; ein Test prüft, dass jede gelistete Domain den
Regel-Parser übersteht — ein Tippfehler bricht so den Build, statt stillschweigend eine
Domain zu verschlucken.
