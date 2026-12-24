# Passwort und MFA zurücksetzen

*Eine englische Fassung dieser Anleitung liegt in [password-reset.md](password-reset.md).*

Wenn der Zugang zur JustDNS-Weboberfläche verloren geht, lässt sich das
Passwort und/oder die Zwei-Faktor-Authentifizierung (TOTP) per Kommandozeile
oder Umgebungsvariable zurücksetzen.

> **Eskalationspfad bei vollständigem Aussperren:** Handy verloren und
> Wiederherstellungscodes weg → ein anderer Admin setzt dein MFA zurück. Kein
> weiterer Admin vorhanden → CLI oder Umgebungsvariable wie unten beschrieben.

## Variante 1: CLI (Native / LXC)

### Konten auflisten

```bash
justdns list-users
```

Zeigt alle Konten mit Rolle an.

### Passwort zurücksetzen

Interaktiv (fragt zweimal):

```bash
justdns reset-password <benutzername>
```

Nicht-interaktiv (Skripte, `docker exec`):

```bash
justdns reset-password <benutzername> --password "neuespasswort"
```

Das Passwort muss 8–1024 Zeichen lang sein.

### MFA zurücksetzen

Nur MFA entfernen (Passwort bleibt):

```bash
justdns clear-mfa <benutzername>
```

Passwort und MFA gleichzeitig zurücksetzen:

```bash
justdns reset-password <benutzername> --clear-mfa
```

> `--clear-mfa` ist nur nötig, wenn das TOTP-Gerät (Authenticator-App) nicht
> mehr verfügbar ist. Wer nur sein Passwort vergessen hat, aber noch Zugriff auf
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

> **Sicherheitshinweis:** Die Variable steht im Klartext in der Compose-Datei.
> Nach dem nächsten Start die Zeile **sofort entfernen** und sicherstellen, dass
> die Datei nicht in einer Versionskontrolle liegt. Andernfalls wird das Passwort
> bei jedem Neustart zurückgesetzt.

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
gleichzeitig zurückzusetzen. Beide Variablen nach dem nächsten Start entfernen.
