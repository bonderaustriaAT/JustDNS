# Passwort und MFA zuruecksetzen

Wenn der Zugang zur JustDNS-Weboberflaeche verloren geht, laesst sich das
Passwort und/oder die Zwei-Faktor-Authentifizierung (TOTP) per Kommandozeile
oder Umgebungsvariable zuruecksetzen.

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

### MFA zuruecksetzen

Nur MFA entfernen (Passwort bleibt):

```bash
justdns clear-mfa <benutzername>
```

Passwort und MFA gleichzeitig zuruecksetzen:

```bash
justdns reset-password <benutzername> --clear-mfa
```

> `--clear-mfa` ist nur noetig, wenn das TOTP-Geraet (Authenticator-App) nicht
> mehr verfuegbar ist. Wer nur sein Passwort vergessen hat, aber noch Zugriff auf
> die Authenticator-App hat, braucht nur `reset-password` ohne `--clear-mfa`.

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

### MFA per Umgebungsvariable entfernen

`JUSTDNS_CLEAR_MFA` beim Start setzen:

```bash
docker run -e JUSTDNS_CLEAR_MFA="admin" ...
```

Oder in `docker-compose.yml`:

```yaml
environment:
  JUSTDNS_CLEAR_MFA: "admin"
```

Kann mit `JUSTDNS_RESET_PASSWORD` kombiniert werden, um Passwort und MFA
gleichzeitig zurueckzusetzen. Beide Variablen nach dem naechsten Start entfernen.
