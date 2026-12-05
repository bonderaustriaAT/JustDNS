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

## Gut zu wissen

- Rewrites und Adress-Objekte sind Teil deiner [Sicherung](backup.de.md).
- Ein Rewrite beantwortet den exakten Namen (und ist eine lokale Antwort, also
  schnell und verlässt nie dein Netzwerk).
- Ein Rewrite gewinnt über jede Sperre: Sperrlisten, Dienste, Zeitpläne,
  Phishing-Schutz und die Fehlersuch-Pause berühren es nie.
- Für Wildcards, TTL je Eintrag oder CNAME gibt es das Modul [JustZone](justzone.de.md).
  Ein Rewrite geht jeder Zone vor und eignet sich so als Ausnahme unter einer Wildcard.

---

## Für die technisch Neugierigen

Rewrites laufen **zuerst** in der Abfrage-Kette — vor Safe Search, vor der Filterung,
vor dem Cache. Ein treffendes Rewrite wird lokal beantwortet und die Abfrage geht nie
nach draußen. Weil es vor der Filterung läuft, ist ein Rewrite bewusst global: es ist
für jeden Client gleich (es gibt kein Rewrite pro Client). Ein Rewrite trifft den
**exakten** Namen; es nutzt keine Subdomain-Wildcards wie Sperr-/Erlauben-Einträge.
Das Rewrite besitzt den Namen für jeden Record-Typ: eine `A`-Abfrage bekommt die
IPv4-Adressen, eine `AAAA`-Abfrage die IPv6-Adressen (nur solange IPv6 an ist), und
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
