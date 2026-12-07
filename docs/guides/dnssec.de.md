# DNSSEC-Validierung

*Eine englische Fassung dieser Anleitung liegt in [dnssec.md](dnssec.md).*

**DNSSEC** ist das Signatursystem, mit dem ein Resolver prüfen kann, dass eine
DNS-Antwort wirklich aus der Zone stammt, die sie vorgibt, und unterwegs nicht
verändert wurde. Ohne DNSSEC kann jeder, der deinen Verkehr manipulieren kann, eine
gefälschte Adresse für einen Namen zurückgeben. Mit eingeschalteter Validierung
prüft JustDNS diese Signaturen selbst und **weist eine Antwort ab, die nicht
besteht** — eine manipulierte Antwort wird so zu einem harten Fehler statt zu einer
falschen Adresse.

Die **DNSSEC**-Seite (in der Seitenleiste unter *Schutz*) zeigt, was diese Prüfung
ergeben hat.

## Die vier Ergebnisse

Jede aufgelöste Anfrage erhält eines von vier Ergebnissen:

- **Gesichert** — eine gültige, lückenlose Signaturkette von der Wurzel bis zur
  Antwort. Die Antwort ist echt.
- **Ungesichert** — die Zone ist nicht signiert, es gibt also nichts zu prüfen. Das
  ist normal: Ein Großteil des Internets ist weiter unsigniert.
- **Manipuliert** (Bogus) — es gab Signaturen, die aber **nicht** bestanden. JustDNS
  weist die Antwort ab und gibt **SERVFAIL** zurück, sodass das Gerät die gefälschten
  Daten nie sieht. Das ist der Fall, den man beachten sollte.
- **Unbestimmt** — es konnte kein Ergebnis ermittelt werden, etwa weil die Vertrauenskette
  nicht auswertbar war. Beim Weiterleiten an Upstream-Server wird es nicht vergeben (siehe
  unten), im [rekursiven Modus](recursive-dns.de.md) kann es vorkommen.

## Die Seite lesen

- **Vier Zähler-Karten** oben zeigen, wie viele Anfragen in jedes Ergebnis fielen.
- **Tippe auf eine Karte**, um die Tabelle darunter auf nur dieses Ergebnis zu filtern;
  tippe erneut (oder auf *Filter zurücksetzen*), um wieder alles zu zeigen.
- Wurde eine Antwort als **Manipuliert** abgewiesen, erscheint oben ein rotes
  **Warnbanner** — eine manipulierte oder fehlerhaft signierte Zone ist einen Blick
  wert.
- Die **Tabelle** listet die zuletzt validierten Anfragen: Zeit, Gerät, Name und ein
  farbiges **Ergebnis-Badge**. Manipulierte Zeilen sind hervorgehoben, damit sie
  auffallen.

## Einschalten

Die DNSSEC-Validierung ist **standardmäßig aus**. Sie wird in der Server-Konfiguration
über die Umgebungsvariable **`JUSTDNS_DNSSEC`** eingeschaltet (auf `1`, `true` oder
`on` setzen) und greift beim Start von JustDNS; im Dashboard gibt es dafür keinen
Schalter. Solange sie aus ist, werden keine Ergebnisse aufgezeichnet und die Seite bleibt
leer.

---

## Für die technisch Neugierigen

*Gilt für die Weiterleitung an Upstream-Server. Im [rekursiven Modus](recursive-dns.de.md)
prüft JustDNS die Signaturkette selbst ab dem Root-Trust-Anchor; dort kann auch das
Ergebnis **Unbestimmt** vorkommen.*

JustDNS ist ein **Forwarder**, kein rekursiver Resolver, und stützt sich daher auf den
validierenden Upstream-Server (die mitgelieferten Vorgaben DNS4EU Protective und
Quad9 validieren beide; wer eigene Upstream-Server wählt, sollte validierende nehmen), statt
die Signaturkette selbst nachzulaufen. Der vollständige
Kettenlauf über einen Forwarder ist unzuverlässig — er kann die `NSEC`/`NSEC3`-Nachweise,
die eine Delegation als unsigniert *beweisen*, nicht immer abrufen —, und eine frühere
Version, die das versuchte, bezahlte dafür damit, einwandfreie unsignierte Domains als
**Manipuliert** einzustufen. Das Ergebnis leitet sich jetzt aus den Signalen des Upstream-Servers
ab:

- Die Anfrage trägt das EDNS-**DO**-Bit, das den Upstream-Server auffordert zu validieren und das
  Ergebnis im **AD**-Flag (Authentic Data) zu melden. Eine Antwort **mit** AD ist
  **Gesichert**; eine schlichte Antwort **ohne** AD stammt aus einer unsignierten Zone und
  ist **Ungesichert**.
- Einen Signaturfehler hält ein validierender Upstream-Server als **SERVFAIL** zurück, statt die
  Daten zu liefern. Um das von einem gewöhnlichen Upstream-Fehler zu unterscheiden,
  wiederholt JustDNS die Anfrage einmal mit gesetztem **CD**-Bit (Checking Disabled): Kommen
  die Daten dann mit abgeschalteter Prüfung zurück, war das ursprüngliche SERVFAIL ein
  Validierungsfehler — **Manipuliert**. Schlägt es weiter fehl, gilt es als echter
  Upstream-Fehler.

Ein **Manipuliert**-Ergebnis wird in **SERVFAIL** ohne Antworten umgewandelt und **nicht
gecacht** — auch nicht durch den Hintergrund-Prefetch in den Cache aufgefrischt —, sodass
eine gefälschte oder manipulierte Antwort nie ein Gerät erreicht. (Negative Antworten,
NXDOMAIN/NODATA, tragen beim Weiterleiten kein Ergebnis, weil uns das AD-Flag auf diesem Weg
nicht vorliegt. Im rekursiven Modus ist auch eine negative Antwort mit ungültiger Signatur
Manipuliert.)

Das Ergebnis entsteht **nur bei eingeschalteter Validierung** — ist DNSSEC aus, wird das
DO-Bit nicht gesetzt und kein Ergebnis gemeldet, sodass sich das Protokoll nicht füllt und die
*Manipuliert → SERVFAIL*-Durchsetzung wirkungslos bleibt. Ändert sich die Einstellung,
werden Antworten verworfen, die unter der anderen Einstellung gecacht wurden, sodass keine
veraltete Antwort den Wechsel überlebt.

**Signatur-Einträge nur für Geräte, die danach fragen.** Bei eingeschalteter Validierung
tragen die Upstream-Antworten `RRSIG`- und `NSEC`/`NSEC3`-Einträge. JustDNS gibt sie nur an
ein Gerät weiter, das selbst das DO-Bit gesetzt hat (RFC 4035), und spiegelt dessen
DO-Bit zurück; jedes andere Gerät bekommt die schlichte Antwort ohne Signatur-Einträge.

Das Ergebnis wird zusammen mit dem
übrigen Anfrage-Ereignis im DuckDB-Store gespeichert, und die Zähler-Karten sind die
Gesamtwerte über die Laufzeit aus der In-Memory-Statistik.

Die Validierung kostet höchstens einen zusätzlichen Roundtrip bei einem Cache-Fehlschlag
(nur wenn der Upstream-Server SERVFAIL liefert, für die CD-Wiederholung); normale Antworten kosten
nichts über das DO-Bit hinaus, und Cache-Treffer sind nicht betroffen.
