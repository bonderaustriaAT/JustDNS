# First-run setup

*A German version of this guide is in [setup.de.md](setup.de.md).*

The first time you open JustDNS, a short **setup wizard** runs. It creates your admin
login and gets DNS working, so you can start using the dashboard right away. You only
see it once — on a fresh install with no account yet.

## Before you start

Have JustDNS reachable in a browser (the address of the machine or container it runs
on). If you already have a [backup](backup.md) from another install, keep the backup
file (`.jdbak`) and its password handy — the wizard can restore from it.

Open the wizard directly from your local network. First-run setup is only accepted
from a local or private address, and it is refused through a reverse proxy (a
request with forwarding headers) unless the container runs with
`JUSTDNS_TRUST_PROXY_SETUP=true`. See [Running JustDNS in Docker](docker.md#security).

A language switcher sits at the top of the wizard, so you can run it in English or
German.

## Step 1 — Choose how to start

- **Set up fresh**: login, resolvers and log retention, with sensible defaults for
  everything else.
- **Restore a backup**: bring back the settings, lists, rewrites, address objects,
  devices, groups, schedules, user accounts and JustConnect from a backup file.
- **Import from Pi-hole or AdGuard** *(beta)*: pull lists, rules and devices out of an
  existing install, live over its API or from an export file. You get a preview before
  anything is written and can deselect areas. See
  [Moving over from Pi-hole and AdGuard](uebernahme.md).

Whichever of the three you pick, you create a login first. A backup then brings its own
accounts along. An import brings none: it only reads lists, rules and devices, and only
adds to what is there.

## Step 2 — Create your admin account

Pick a **Username** and **Password** (at least 8 characters, entered again under
**Repeat password**). This is the login you'll use for the dashboard from now on. On a
fresh setup you can also fill in **Name of this instance** here (default: JustDNS),
shown in the top bar and handy if you run more than one. Store the password somewhere
safe. If it is lost, reset it from the command line or through an environment variable,
see [Resetting password and MFA](password-reset.md).

The account is created the moment you move on from this step, and its credentials
can't be changed later in the wizard.

## If you chose "Set up fresh"

**Step 3: Which resolvers?** Choose how JustDNS looks up names it doesn't answer
itself. The profile sets which DNS servers are used and how eagerly answers are
cached:

- **Privacy**: privacy-friendly EU resolvers; nothing is served past its validity.
- **Balanced**: a good mix of privacy and speed (the default).
- **Speed**: the fastest public resolvers and an aggressively warm cache.

You can change this later under [Settings](settings.md).

**Step 4: Almost done.** Under **Keep logs for**, pick how many days of query history
to keep (7, 30, 90 or 365), review the summary (instance, resolvers, retention) and
click **Finish**. You land on the dashboard, signed in.

## If you chose "Restore a backup"

**Step 3: Restore a backup.** Select your **Backup file** (`.jdbak`) and enter the
**Backup password** it was downloaded with, then click **Restore & start**. JustDNS
checks it's a real JustDNS backup and refuses anything else; a wrong password is
reported as such. On success, your settings, lists, rewrites, address objects,
devices, groups, schedules, user accounts and JustConnect come back and you land on
the dashboard. An older,
unencrypted backup still restores too: leave the password empty for it.

Note: you still create an admin account in step 2, because the restore needs a signed-in
administrator. After the restore the other accounts from the backup apply with their old
passwords. The account from step 2 keeps the password and second factor you just set, even
if the backup has an account with the same name.

## Dashboard over HTTPS

New installs serve the dashboard over HTTPS on port `9443` out of the box, with the
HTTP port `8080` redirecting to it. The self-signed Standard certificate causes a
browser warning on the first visit — accept it once to continue. To remove the warning
permanently, upload a trusted certificate or set one up with
[JustACME](justacme.md) on the [Certificates](certificates.md) page.

If you prefer plain HTTP, switch off HTTPS and the redirect under
**System → Certificates → Dashboard over HTTPS**.

## What next

- Point a device's DNS at JustDNS and watch the [Overview](overview.md) come alive.
- Name your devices so the [query log](query-log.md) reads in plain language — see
  [Devices](devices.md).
- Tune what gets blocked globally, then refine per device or group with
  [policies](policies.md).
- Protect your login with a second factor (TOTP), see
  [Users, roles & two-factor](users-roles-mfa.md).

---

## For the technically curious

The wizard is gated on whether an admin account exists; once one does, the route is
closed and the normal login takes over. The setup request itself is refused from a
public source address, and from a request carrying `X-Forwarded-For`, `Forwarded` or
`X-Real-IP` unless `JUSTDNS_TRUST_PROXY_SETUP` is set. Both branches create the
account first, because every later call (saving settings, restoring a backup) is
authenticated, the restore in particular runs as an authenticated request against
the same endpoint the Settings page uses. "Set up fresh" reads the stored settings and
saves them back with only the fields the wizard exposes changed (instance name, speed
profile, log retention); the server also changes only the fields a save carries, so
untouched settings keep their default values. The speed profile maps to a resolver
set; retention is the window the [query log](query-log.md) store prunes to.
Everything the wizard writes lands on the `/data` volume, so it survives image
updates and restarts.
