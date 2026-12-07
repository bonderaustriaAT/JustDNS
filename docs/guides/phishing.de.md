# Phishing-Schutz

*Eine englische Fassung dieser Anleitung liegt in [phishing.md](phishing.md).*

Blocklisten arbeiten über Mitgliedschaft: Steht ein Name auf der Liste, wird er
geblockt. Gegen gezieltes **Phishing** hilft das kaum. Eine frisch registrierte
Nachahmer-Domain — ein kyrillisches „а" in `pаypal.com`, ein `micros0ft-login.com`,
ein als `xn--…` kodierter Punycode-Name — steht auf keiner Liste, weil es sie
gestern noch nicht gab. Der **Phishing-Schutz** ergänzt deshalb eine **berechnete**
Erkennungsschicht neben dem Blocker:

- **Nachahmer-Erkennung** — verwechselbare Zeichen (Homoglyphen) und Punycode,
  geprüft gegen eine Liste geschützter Marken. Vollständig lokal, keine externe
  Anfrage.
- **Neu registrierte Domains (NRD)** — ein Abo frischer Domains über die
  Listen-Infrastruktur, das **nicht** in die Blocklisten einfließt, sondern eigens in
  den Phishing-Schutz.

Die **Phishing-Schutz**-Seite liegt im Menü direkt unter *DNSSEC*.

## Warnen oder blocken

Für jede der beiden Kategorien entscheidest du selbst zwischen zwei Modi:

- **Warnen** — die Antwort bleibt **unverändert**, der Treffer wird nur am
  Protokoll markiert und, wenn du magst, per Webhook gemeldet. Das ist der
  Standard: Eine Nachahmer-Prüfung hat Fehlalarme, Warnen ist also die sichere
  Wahl.
- **Blocken** — der Name wird wie ein normaler Block abgewiesen, noch vor der
  Auflösung. Nimm das bewusst, vor allem bei NRD: Viele frische Domains sind
  harmlos.

„Warnen" ist dabei kein eigener Antwortweg, sondern nur ein Vermerk — genau wie
das DNSSEC-Ergebnis. Das Gerät bekommt dieselbe Antwort wie ohne Phishing-Schutz.

## Die Seite bedienen

- Ganz oben schaltet ein **Hauptschalter** den Phishing-Schutz als Ganzes ein
  oder aus. Ist er aus, prüft nichts, und die Karten darunter sind ohne Wirkung.
- Die Karte **Nachahmer-Erkennung** hat ein **Warnen/Blocken**-Segment und
  darunter die geschützten Marken, nach Gruppe sortiert (*Technik & E-Mail*,
  *Banken Österreich*, *Banken Deutschland*). Jede Marke ist ein Chip: Antippen schaltet eine
  mitgelieferte Marke ab oder wieder an. Über das Eingabefeld fügst du **eigene
  Marken** als Domain hinzu (etwa `meine-firma.at`) und entfernst sie wieder.
  Der erste Namensteil dieser Domain wird zum geschützten Wort.
- Die Karte **Neu registrierte Domains** hat einen eigenen Schalter
  (*NRD-Warnung aktiv*), ein **Warnen/Blocken**-Segment und die
  **NRD-Listen** zum Anklicken (siehe unten). Je mehr Fenster aktiv sind, desto
  weiter reicht die Abdeckung, und desto mehr Arbeitsspeicher kostet die Liste.
- Ein **Webhook-Schalter** (*Webhook-Benachrichtigung bei Treffern*) meldet Treffer
  zusätzlich über die globalen [Benachrichtigungen](notifications.de.md). Er lässt
  sich erst einschalten, wenn unter Einstellungen ein Webhook eingerichtet ist.
  Meldungen werden pro Gerät und
  Domain zusammengefasst: Eine offene Seite, die laufend dieselbe Domain
  auflöst, löst höchstens eine Meldung pro Stunde aus, nicht im Sekundentakt.
- Darunter zeigt eine **Trefferliste** die letzten Phishing-Treffer aus dem
  Protokoll, jeweils mit Art (*Nachahmer*, *Punycode*, *Neu registriert*) und
  Modus (*Gewarnt* oder *Geblockt*).

Ein Treffer taucht außerdem direkt im [Protokoll](query-log.de.md) auf: als
kleine *Phishing*-Pille in der Statusspalte neben der Quelle (bernstein beim
Warnen, rot beim Blocken). Art und nachgeahmte Marke stehen im Tooltip und als
eigenes Feld in der Detailansicht einer Zeile. Namen stehen dort in ihrer
ASCII-Form, ein Punycode-Name erscheint also als `xn--…`, genau so, wie er
angefragt wurde.

## Die NRD-Feeds anklicken

Die neu registrierten Domains kommen als Listen-Abo, aufgeteilt in Zeitfenster,
jedes mit einem Klick aktivierbar:

- **Letzte 7 Tage**: das kleinste Fenster, rund 40 MB.
- **Tage 8 bis 14**: zusammen mit dem 7-Tage-Fenster die vollen letzten 14 Tage
  (rund 46 MB).
- **Tage 15 bis 21** und **Tage 22 bis 28** — für breitere Abdeckung, wenn der
  Speicher reicht (rund 48 MB und 50 MB).

Quelle ist das offen gepflegte **HaGeZi**-NRD-Projekt (GPLv3). Die Fenster sind
bewusst getrennt: Jede Datei bleibt klein genug, und du lädst nur, was du
wirklich brauchst. Auf kleinen Geräten reicht oft schon das 7-Tage-Fenster; es
trägt als Startwahl das Abzeichen *Empfohlen*. Keines der Fenster ist von Haus aus
eingeschaltet, damit nicht versehentlich Dutzende MB gezogen werden. Unter jedem
Schalter zeigt eine Statuszeile die Anzahl der Domains, sobald die Liste da ist,
oder einen Fehler, wenn ihre Quelle ausfiel.

## Einschalten

Der Phishing-Schutz ist **standardmäßig aus**. Alles wird über das Dashboard
gesteuert — der Hauptschalter, die Modi, die Marken und die NRD-Feeds. Eine
Änderung wirkt **sofort**, ohne Neustart. Solange der Hauptschalter aus ist, wird
nichts geprüft und kein Phishing-Vermerk aufgezeichnet (die Anfragen selbst
landen wie gewohnt im Protokoll).

---

## Für die technisch Neugierigen

Der Phishing-Schutz ist kein zweiter Blocker im Hot-Path, sondern eine einzelne
Auswertung des angefragten Namens vor der Auflösung, genau an der Stelle des
bestehenden Block-Checks:

- **Punycode.** Der angefragte Name bleibt in seiner ASCII-Form, ein `xn--`-Label
  kommt also als solches an. Jedes `xn--`-Label wird einzeln nach Unicode
  dekodiert und dann gegen die Marken abgeglichen. So fällt ein Name auf, der
  ausgeschrieben harmlos aussieht, dekodiert aber eine Marke nachahmt.
- **Homoglyph.** Für jedes Label des Namens und für jeden durch Bindestrich
  getrennten Teil davon (so fällt auch `micros0ft-update.com` auf) wird ein
  „Skeleton" gebildet,
  eine kuratierte, kompilierte Confusable-Tabelle bildet verwechselbare Zeichen
  auf eine Normalform ab (`0→o`, `1→l`, kyrillisch `а→a`, griechisch …). Stimmt
  das Skeleton mit dem einer geschützten Marke überein, die Domain ist aber
  **nicht** die echte Marken-Domain, ist das ein Treffer. Die echte Domain und
  legitime internationalisierte Namen lösen bewusst **keinen** Treffer aus.
- **NRD.** Die registrierbare Domain wird gegen die aktive NRD-Menge geprüft —
  reine Mengen-Mitgliedschaft, wie beim Blocker.

Die effektive Markenliste ist *mitgeliefert − abgeschaltete + eigene*. Der
Detektor hält seine Konfiguration in einem Atomic-Swap; ändert sich etwas am
Dashboard oder wird ein NRD-Feed aktualisiert, wird die Konfiguration neu gebaut
und ausgetauscht, ohne die Auflösung zu unterbrechen. Ein **Warn**-Treffer wird
wie das DNSSEC-Ergebnis zusammen mit dem Anfrage-Ereignis im DuckDB-Store abgelegt;
ein **Block**-Treffer schreibt die Block-Antwort und kehrt zurück, bevor der
Upstream-Server überhaupt gefragt wird. Deine eigenen DNS-Rewrites sind ausgenommen, und
solange der Schutz pausiert ist (*Schutz pausieren*), pausiert auch der
Phishing-Block.

Zum Speicher: Eine NRD-Menge ist groß. Das 14-Tage-Fenster liegt bei grob 86 MB,
die vollen 28 Tage bei grob 184 MB (die Größen, die die Seite je Liste nennt). Auf
einer kleinen Node lohnt es, mit dem 7-Tage-Fenster zu beginnen und nur bei Bedarf zu erweitern.

**Noch nicht verdrahtet:** Eine optionale Online-Prüfung des Registrierungsdatums
per **RDAP** ist in der Konfiguration vorgesehen (standardmäßig aus, der einzige
Weg, auf dem ein Domainname die Node verließe), aber im Dashboard noch nicht
freigeschaltet. Bis dahin bestimmt allein, welche NRD-Fenster du aktiviert hast,
wie weit „neu registriert" offline reicht.
