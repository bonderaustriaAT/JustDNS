# Übernahme aus Pi-hole und AdGuard Home

*Eine englische Fassung dieser Anleitung liegt in [uebernahme.md](uebernahme.md).*

Wer von Pi-hole oder AdGuard Home auf JustDNS wechselt, will seine Listen, Regeln und
Gerätenamen nicht noch einmal eintippen. Die Übernahme liest die alte Installation und legt
daraus an, was JustDNS abbilden kann. Sie **ergänzt nur**: vorhandene Abos, Regeln und Geräte
bleiben unangetastet, Dubletten werden übersprungen und nur gezählt. Es wird nichts ersetzt
und nichts gelöscht.

## Keine Konten, keine Passwörter

Benutzer, Passwörter, Sitzungen und API-Token der Quelle werden **niemals** übernommen. Dein
JustDNS-Login bleibt das, das du selbst angelegt hast.

Die Zugangsdaten, die du für den Zugriff auf Pi-hole oder AdGuard eingibst, gelten nur für
diesen einen Lauf. Sie landen in keiner Einstellung, keinem Backup, keinem Bericht und keinem
Protokoll. Für einen späteren Lauf gibst du sie erneut ein. Die `setupVars.conf` von Pi-hole
wird nie gelesen, dort steht das Web-Passwort.

## Wann du das nutzt

- Beim ersten Start von JustDNS: Der Einrichtungsassistent bietet neben **Neu einrichten** und
  **Backup einspielen** auch **Aus Pi-hole oder AdGuard übernehmen** an.
- Später jederzeit: **Einstellungen → Übernahme**. Nur Administratoren, und im Cluster nur auf
  der Hauptnode.

Beide Wege führen durch dieselben drei Schritte: **Quelle**, **Vorschau**, **Fertig**.

## Schritt 1: Quelle

Du hast zwei Wege.

**Live verbinden.** Du gibst die Adresse der laufenden Quelle an, etwa `http://192.168.1.2`
oder `http://pi.hole:3000`, dazu das Passwort. Bei AdGuard Home kommt der Benutzername der
Oberfläche dazu, bei Pi-hole bleibt das Feld leer. Die Art der Quelle lässt du erkennen oder
wählst sie aus. **Quelle prüfen** meldet Art und Version, ohne etwas zu lesen oder zu
schreiben. Angesprochen wird nur genau diese Adresse, einer Weiterleitung wird nicht gefolgt.

**Datei hochladen.** Für Pi-hole v5 gibt es keine nutzbare Schnittstelle, dafür ein
Teleporter-Archiv aus **Settings → Teleporter**. Ebenso geht eine direkt hochgeladene
`gravity.db`. Von AdGuard Home passt die `AdGuardHome.yaml`. Die Datei darf bis 64 MB groß
sein.

## Schritt 2: Vorschau

Die Vorschau liest die Quelle und schreibt nichts. Je Bereich stehen drei Zahlen:

| Zahl | Bedeutung |
|---|---|
| **neu** | gibt es in dieser JustDNS-Instanz noch nicht, würde angelegt |
| **Dublette** | gibt es schon, wird übersprungen |
| **abgelehnt** | kann JustDNS nicht abbilden, Grund steht darunter |

Jeder Bereich hat einen Haken. Was du abwählst, wird nicht geschrieben.

Darunter stehen die nicht übernommenen Posten, nach Grund gruppiert und mit Beispielen, und die
Bereiche, die nur gezählt werden. Beides steht vollständig im Bericht.

## Schritt 3: Fertig

Nach dem Übernehmen zeigt derselbe Aufbau **angelegt**, **Dublette** und **fehlgeschlagen**.
**Bericht herunterladen** gibt dir eine Textdatei mit allen Zahlen und jedem nicht übernommenen
Posten; sie enthält keine Zugangsdaten. Berichte werden nur eine Stunde vorgehalten, lade sie
also gleich herunter.

Bricht ein Lauf ab, steht das deutlich da, samt der Zahl der bereits angelegten Einträge. Die
bleiben erhalten. Ein erneuter Lauf derselben Quelle legt nur das Fehlende an, denn alles
bereits Vorhandene gilt dann als Dublette.

## Was übernommen wird

| Aus der Quelle | Wird in JustDNS |
|---|---|
| Pi-hole `adlist`, AdGuard `filters` | Blocklisten-Abos, abgeschaltete bleiben abgeschaltet |
| Pi-hole Deny exakt, AdGuard Blockzeilen | Blockregeln, in der Quelle abgeschaltete bleiben abgeschaltet |
| Pi-hole Allow exakt, AdGuard `@@`-Zeilen | Freigaben, in der Quelle abgeschaltete bleiben abgeschaltet |
| `*.example.com` | `example.com`, denn JustDNS trifft Subdomains ohnehin per Suffix |
| Pi-hole-Wildcard als Regex `(\.\|^)name\.tld$` | normale Domain |
| Pi-hole `client`, AdGuard `clients` mit Namen | Geräte, Ziel ist die IP oder das CIDR |

Bei Pi-hole steht der Gerätename im Kommentar, nicht im Feld `name`, das ist der aufgelöste
Hostname und oft leer. Geräte ohne Namen werden nicht angelegt, sondern aufgelistet.

Ein Eintrag, den die Quelle abgeschaltet führt, kommt abgeschaltet an: er steht in deiner Liste
und greift nicht, bis du ihn einschaltest. Der Bericht nennt je Bereich, wie viele das waren.

## Was ausdrücklich nicht übernommen wird

Diese Bereiche werden nur gezählt und benannt, damit du weißt, was von Hand nachzutragen ist:

| Bereich | Warum | Wo du es nachträgst |
|---|---|---|
| Benutzer, Passwörter, Token | wird nie übernommen | [Benutzer & Rollen](users-roles-mfa.de.md) |
| Gruppen und ihre Zuordnungen | andere Form in JustDNS | [Richtlinien](policies.de.md) |
| DNS-Rewrites | müssen geprüft werden | [DNS-Rewrites](rewrites.de.md) |
| Lokale A- und CNAME-Einträge (`custom.list`) | andere Form | [JustZone](justzone.de.md) oder [DNS-Rewrites](rewrites.de.md) |
| Upstream-Server, DoH/DoT, Safe Search, Blockmodus, Cache | sind Einstellungen dieser Instanz | [Einstellungen](settings.de.md) |
| DHCP-Server | JustDNS vergibt keine Adressen | im Router |
| Statistik und Protokoll | gehören zur alten Instanz | nichts |
| Freie Regex-Regeln | JustDNS filtert ohne Regex-Engine | als Domain in [Listen](lists.de.md) nachbauen |
| Regeln mit einschränkenden Optionen (`$dnstype=`, `$client=`) | nicht abbildbar | je nach Fall Gerät oder Liste |
| Geräte nur per MAC-Adresse oder ClientID | JustDNS adressiert über IP oder CIDR | [Geräte](devices.de.md) mit fester IP |
| Geräte ohne Namen | ein Gerät braucht einen Namen | [Geräte](devices.de.md) |
| Geräte mit mehreren Adressen in der Quelle | ein Gerät in JustDNS hat genau eine Adresse | je Adresse ein [Gerät](devices.de.md) |
| Abo-Adressen, die auf den Knoten selbst oder ins eigene Netz zeigen | werden nicht abgerufen | Abo von Hand in [Listen](lists.de.md) |

## Nachtragen von Hand

Der Bericht ist die Arbeitsliste. Geh ihn von oben nach unten durch:

1. **Regex-Zeilen**: Prüfe, welche davon du wirklich brauchst. Meist ist es eine Domain mit
   Subdomains, und die trägst du als normale Blockregel ein, JustDNS trifft Subdomains von
   selbst.
2. **Rewrites und lokale Einträge**: Name und Ziel stehen im Bericht. Einzelne Namen legst du
   als [DNS-Rewrite](rewrites.de.md) an, eine ganze Zone mit Wildcard in
   [JustZone](justzone.de.md).
3. **Gruppen**: Die Namen stehen im Bericht. In JustDNS baust du sie als
   [Richtlinien pro Gerät oder Gruppe](policies.de.md) nach.
4. **Geräte über MAC oder ohne Namen**: Gib dem Gerät im Router eine feste Adresse und trage es
   dann unter [Geräte](devices.de.md) ein.
5. **Einstellungen der alten Instanz**: Upstream-Server und Blockverhalten setzt du einmal unter
   [Einstellungen](settings.de.md).

## Zweimal laufen lassen

Derselbe Lauf noch einmal schadet nichts. Was schon da ist, zählt als Dublette und wird
übersprungen. Das ist auch der Weg, wenn du in der alten Installation noch etwas nachträgst
oder ein Lauf abgebrochen ist.
