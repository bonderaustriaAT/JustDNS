# Password and MFA Reset

If you lose access to the JustDNS web interface, you can reset a user's password
and/or two-factor authentication (TOTP) from the command line or via an
environment variable.

## Option 1: CLI (Native / LXC)

### List accounts

```bash
justdns list-users
```

Shows all configured accounts with their role.

### Reset a password

Interactive (prompts twice):

```bash
justdns reset-password <username>
```

Non-interactive (scripts, `docker exec`):

```bash
justdns reset-password <username> --password "newpassword"
```

The password must be 8–1024 characters.

### Reset MFA

Remove MFA only (password stays unchanged):

```bash
justdns clear-mfa <username>
```

Reset password and MFA at the same time:

```bash
justdns reset-password <username> --clear-mfa
```

> `--clear-mfa` is only needed when the TOTP device (authenticator app) is no
> longer available. If the user only forgot their password but still has access to
> their authenticator app, a plain `reset-password` without `--clear-mfa` is
> sufficient.

## Option 2: Environment Variable (Docker)

Set `JUSTDNS_RESET_PASSWORD` when starting the container:

```bash
docker run -e JUSTDNS_RESET_PASSWORD="admin:newpassword" ...
```

Or add it to your `docker-compose.yml`:

```yaml
environment:
  JUSTDNS_RESET_PASSWORD: "admin:newpassword"
```

Format: `username:password` (the first colon separates; the password may contain
colons). JustDNS resets the password on startup, logs a warning, removes the
variable from the process environment, and then continues normally.

**Remove the variable after the next start** so the password is not reset on
every restart.

### Clear MFA via Environment Variable

Set `JUSTDNS_CLEAR_MFA` when starting the container:

```bash
docker run -e JUSTDNS_CLEAR_MFA="admin" ...
```

Or add it to your `docker-compose.yml`:

```yaml
environment:
  JUSTDNS_CLEAR_MFA: "admin"
```

Can be combined with `JUSTDNS_RESET_PASSWORD` to reset both password and MFA at
once. Remove both variables after the next start.
