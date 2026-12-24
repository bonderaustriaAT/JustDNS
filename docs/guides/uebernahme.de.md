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
oder `http://pi.hole:3000`, dazu das Passwort. Beginnt die Adresse mit `http://`, gehen
Benutzername und Passwort im Klartext über das Netz; im eigenen Netz ist das meist hinnehmbar,
über fremde Netze nimm `https://` oder lade die Datei der Quelle hoch. Die Oberfläche weist
darauf hin, sobald du eine `http://`-Adresse einträgst. Bei AdGuard Home kommt der Benutzername der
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
| Freigabe `shop.beispiel.de` | Freigabe für `shop.beispiel.de` **und alle Subdomains** |
| `*.example.com` | `example.com`, denn JustDNS trifft Subdomains ohnehin per Suffix |
| Pi-hole-Wildcard als Regex `(\.\|^)name\.tld$` | normale Domain |
| Pi-hole `client`, AdGuard `clients` mit Namen | Geräte, Ziel ist die IP oder das CIDR |

Bei Pi-hole steht der Gerätename im Kommentar, nicht im Feld `name`, das ist der aufgelöste
Hostname und oft leer. Geräte ohne Namen werden nicht angelegt, sondern aufgelistet.

**Eine übernommene Freigabe wirkt in JustDNS weiter als in der Quelle.** JustDNS trifft
Einträge per Suffix, ein exakter Eintrag gilt also auch für alle Subdomains. In Pi-hole und
AdGuard Home gilt eine exakte Freigabe nur für den genannten Namen. Aus `shop.beispiel.de` wird
damit auch `werbung.shop.beispiel.de` freigegeben. Für Blockregeln ist das erwünscht, bei
Freigaben ist es eine Ausweitung: Die Vorschau nennt das ausdrücklich, geh die übernommenen
Freigaben danach einmal durch.

Ein Eintrag, den die Quelle abgeschaltet führt, kommt abgeschaltet an: er steht in deiner Liste
und greift nicht, bis du ihn einschaltest. Schon die Vorschau nennt je Bereich, wie viele das
sind, der Bericht ebenso.

## Was ausdrücklich nicht übernommen wird

Ein Teil davon steht im Bericht, mit Zahl und Namen, damit du weißt, was von Hand nachzutragen
ist. Was dort gemeldet wird, hängt davon ab, woher gelesen wurde: nicht jede Quelle gibt jeden
Bereich her.

| Bereich | Pi-hole v6 (API) | Pi-hole v5 (Teleporter) | Pi-hole v5 (`gravity.db`) | AdGuard (API) | AdGuard (`.yaml`) | Wo du es nachträgst |
|---|---|---|---|---|---|---|
| Gruppen | Name | Name | Name | nein | nein | [Richtlinien](policies.de.md) |
| DNS-Rewrites und CNAME | Name | Name | nein | Name | Name | [DNS-Rewrites](rewrites.de.md) |
| Lokale A-Einträge | Name | Name | nein | nein | nein | [JustZone](justzone.de.md) |
| Upstream-Server | nur Zahl | nein | nein | nein | nein | [Einstellungen](settings.de.md) |
| Reverse-Server | nur Zahl | nein | nein | nein | nein | [Einstellungen](settings.de.md) |
| Konten der Quelle | nein | nein | nein | nein | nur Zahl | [Benutzer & Rollen](users-roles-mfa.de.md) |

„Name" heißt: der Bericht nennt die Posten einzeln, bis zu 50 je Bereich. „Nur Zahl" heißt: der
Bericht nennt, wie viele es sind. „Nein" heißt: die Quelle gibt den Bereich auf diesem Weg
nicht her, der Bereich taucht im Bericht gar nicht auf.

Diese Bereiche werden nirgends gelesen und darum auch nicht gemeldet:

| Bereich | Warum | Wo du es nachträgst |
|---|---|---|
| Benutzer, Passwörter, Token | wird nie übernommen und nie gelesen | [Benutzer & Rollen](users-roles-mfa.de.md) |
| DoH/DoT, Safe Search, Blockmodus, Cache | sind Einstellungen dieser Instanz | [Einstellungen](settings.de.md) |
| DHCP-Server | optional per [JustDHCP](dhcp.de.md) (Beta-Modul), sonst im Router | [JustDHCP](dhcp.de.md) oder Router |
| Statistik und Protokoll | gehören zur alten Instanz | nichts |

Diese einzelnen Posten stehen mit Grund im Bericht, Zeile für Zeile:

| Posten | Warum | Wo du es nachträgst |
|---|---|---|
| Freie Regex-Regeln | JustDNS filtert ohne Regex-Engine | als Domain in [Listen](lists.de.md) nachbauen |
| Regeln mit einschränkenden Optionen (`$dnstype=`, `$client=`) | nicht abbildbar | je nach Fall Gerät oder Liste |
| Geräte nur per MAC-Adresse oder ClientID | JustDNS adressiert über IP oder CIDR | [Geräte](devices.de.md) mit fester IP |
| Geräte ohne Namen | ein Gerät braucht einen Namen | [Geräte](devices.de.md) |
| Geräte mit mehreren Adressen in der Quelle | ein Gerät in JustDNS hat genau eine Adresse | je Adresse ein [Gerät](devices.de.md) |
| AdGuard-Kosmetikregeln (`##`, `#%#`, `#@#`) | blenden Teile einer Seite aus, haben mit Namensauflösung nichts zu tun | nichts, ein Werbeblocker im Browser |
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

## Wenn es klemmt

Die Meldung sagt, woran es liegt, und unterscheidet drei Faelle:

| Meldung | Was los ist | Was du tust |
|---|---|---|
| Anmeldung an der Quelle abgelehnt | Die Quelle hat geantwortet und das Passwort abgelehnt | Passwort prüfen, bei AdGuard Home auch den Benutzernamen |
| Quelle nicht erreichbar | Niemand hat geantwortet, oder die Verbindung brach ab | Adresse, Port und Firewall prüfen |
| Zertifikat der Quelle wird nicht anerkannt | `https://` gegen ein eigenes Zertifikat, wie Pi-hole und AdGuard es im Heimnetz oft mitbringen | `http://` angeben oder die Datei der Quelle hochladen |
| `/api/domains` antwortete mit HTTP 500 | Die Anmeldung hat geklappt, ein einzelner Abruf nicht | Pfad und Statuswert nennen den Endpunkt, Protokoll der Quelle ansehen |

## Zweimal laufen lassen

Derselbe Lauf noch einmal schadet nichts. Was schon da ist, zählt als Dublette und wird
übersprungen. Das ist auch der Weg, wenn du in der alten Installation noch etwas nachträgst
oder ein Lauf abgebrochen ist.
