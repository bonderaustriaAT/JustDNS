# Erweiterte Adblock-Syntax

JustDNS unterstuetzt neben den drei Grundformaten (Domain, Hosts-Datei,
`||domain^`) auch erweiterte Adblock-Regeln mit Optionen.

## Unterstuetzte Optionen

### `$important`

Erhoeht die Prioritaet einer Blockregel. Eine `$important`-Regel
blockiert auch dann, wenn eine Ausnahme (`@@`) existiert.

```
||tracker.example^$important
```

### `@@` Ausnahmen

Hebt eine Blockregel fuer eine Domain auf. Funktioniert in Blocklisten,
nicht nur in der Freigabeliste.

```
@@||safe.example^
@@||cdn.example^$important
```

### `$dnstype`

Blockiert nur bestimmte DNS-Abfragetypen. Mehrere Typen mit `|` trennen.
Mit `~` werden Typen ausgeschlossen.

```
||example.com^$dnstype=AAAA
||tracker.com^$dnstype=A|AAAA
||example.com^$dnstype=~MX
```

Unterstuetzte Typen: A, NS, CNAME, SOA, PTR, MX, TXT, AAAA, SRV,
NAPTR, DNSKEY, HTTPS, SVCB, ANY.

### `$denyallow`

Schliesst Domains von einer Blockregel aus. Nuetzlich fuer breite Regeln
mit einzelnen Ausnahmen.

```
||example.com^$denyallow=safe.example.com|cdn.example.com
```

### Kombinationen

Optionen lassen sich kombinieren:

```
||tracker.com^$important,dnstype=AAAA
@@||cdn.example^$dnstype=A
```

## Prioritaet

1. `@@`-Regeln mit `$important` (hoechste)
2. Blockregeln mit `$important`
3. `@@`-Ausnahmen
4. Normale Blockregeln + Domain-Listen
5. Freigabeliste (niedrigste)

## Nicht unterstuetzt (Browser-Level)

Folgende Optionen ergeben auf DNS-Ebene keinen Sinn und werden ignoriert:

- Kosmetische Filter (`##`, `#@#`)
- `$script`, `$image`, `$third-party` (HTTP-Level)
- Pfad-basierte Regeln (DNS loest nur Domains auf)
