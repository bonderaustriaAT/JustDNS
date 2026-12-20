# Passwort zuruecksetzen

Wenn der Zugang zur JustDNS-Weboberflaeche verloren geht, laesst sich das
Passwort per Kommandozeile oder Umgebungsvariable zuruecksetzen.

## Variante 1: CLI (Native / LXC)

### Konten auflisten

```bash
justdns list-users
```

Zeigt alle Konten mit Rolle an.

### Passwort zuruecksetzen

Interaktiv (fragt zweimal):

```bash
justdns reset-password <benutzername>
```

Nicht-interaktiv (Skripte, `docker exec`):

```bash
justdns reset-password <benutzername> --password "neuespasswort"
```

Das Passwort muss 8–1024 Zeichen lang sein.

## Variante 2: Umgebungsvariable (Docker)

`JUSTDNS_RESET_PASSWORD` beim Start setzen:

```bash
docker run -e JUSTDNS_RESET_PASSWORD="admin:neuespasswort" ...
```

Oder in `docker-compose.yml`:

```yaml
environment:
  JUSTDNS_RESET_PASSWORD: "admin:neuespasswort"
```

Format: `benutzername:passwort` (der erste Doppelpunkt trennt; das Passwort darf
Doppelpunkte enthalten). JustDNS setzt das Passwort beim Start, loggt eine
Warnung, entfernt die Variable aus dem Prozess und startet dann normal weiter.

**Variable nach dem naechsten Start entfernen**, damit das Passwort nicht bei
jedem Neustart zurueckgesetzt wird.
