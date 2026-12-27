# Design

*Eine englische Fassung dieser Anleitung liegt in [design.md](design.md).*

Die Oberfläche bringt vier Farbwelten mit. Ein Klick genügt, und jede Seite sieht
anders aus: Hintergrund, Karten, Linien, Signalfarbe und Schatten wechseln
zusammen. Die Wahl gilt nur für deinen Browser, nicht für andere Benutzer und
nicht für andere Geräte.

## Umschalten

Das Design steckt dort, wo auch die Sprache steht:

- **Am Rechner**: oben rechts auf deinen Benutzer klicken, Zeile **Design**.
- **Am Handy**: Tab **Mehr**, unten im Abschnitt mit deinem Benutzernamen,
  Zeile **Design**.

Vier runde Farbtupfer zeigen jede Farbwelt im aktuellen Modus. Der aktive hat
einen Ring. Ein Klick stellt sofort um, ohne Neuladen und ohne Speichern.

## Die vier Farbwelten

| Farbwelt | Charakter |
| --- | --- |
| **Horizont** | Die Voreinstellung: grüner Signalton, weicher Verlauf, Glasflächen |
| **Nacht** | Neutrales Grau mit blauem Signalton, ruhiger und kühler |
| **Bernstein** | Warmes Papier mit Bernsteinton, angenehm am Abend |
| **Kontrast** | Harte Linien, kein Glas, kein Schein, maximaler Textkontrast |

**Kontrast** ist für Bildschirme bei starkem Licht und für alle gedacht, denen
die weichen Flächen zu wenig Trennung geben.

## Hell und dunkel

Hell oder dunkel bleibt eine eigene Einstellung und ist unabhängig von der
Farbwelt. Jede der vier gibt es in beiden Varianten. Umgeschaltet wird sie mit
dem Sonne- bzw. Mond-Symbol oben in der Kopfzeile, am Handy mit der Zeile
**Dunkles Design** bzw. **Helles Design** im Tab **Mehr**. Ohne eigene Wahl folgt
JustDNS dem Gerät.

## Wo die Wahl liegt

Farbwelt und Hell/Dunkel stehen im lokalen Speicher des Browsers
(`justdns.skin` und `justdns.theme`). Sie werden nicht zum Node übertragen und
sind in keiner Sicherung enthalten. Löschst du die Browserdaten, startet die
Oberfläche wieder mit **Horizont** und folgt dem Gerät.
