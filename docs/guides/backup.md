# Backup & restore

*A German version of this guide is in [backup.de.md](backup.de.md).*

A **backup** saves your whole JustDNS configuration to a single file you can keep
safe, move to another machine, or restore after a reinstall. Backup and restore live
under [Settings](settings.md) in **Backup & restore** (and restore is also offered
during [first-run setup](setup.md)). The same card can also write a backup to a
network share on a schedule (see [Automatic backup](#automatic-backup-to-a-network-share)).

## What's in a backup

Everything you configured in the dashboard:

- Your settings (resolvers, Safe Search, block response, logging, …)
- Your allow and block lists and your feed subscriptions
- Your DNS rewrites and address objects
- Your named devices, groups and their [policies](policies.md)
- Your [schedules](schedules.md) and JustPort names
- All user accounts with role, password hash, two-factor sign-in and API tokens
- [JustConnect](justconnect.md): folders, connections, rights, trusted host keys and
  the stored SSH keys and passwords
- [JustACME](justacme.md): DNS providers with their tokens, the list of certificates,
  account and account keys (JustACME fetches the certificates themselves again after a
  restore)

Because accounts and SSH keys are in it, a backup is always encrypted: with your
password for a download and for the automatic backup, with the admin password or else the
node key for the safety backup before an update. Treat the file and its password like a password vault.

**What's left out, on purpose:** the query log (it's history, and it regenerates) and
the stored certificates, the JustDNS CA included (create a new one after a
restore on a fresh node and install it again on your devices). The write-only secrets are left out too: the notification
webhook URL, the metrics token and the passwords of the automatic backup.

## Make a backup

1. Open **Settings** → **Backup & restore**.
2. Type an **Encryption password**, then type it again to confirm (**Repeat password**).
3. Click **Download backup**.
4. A single encrypted `.jdbak` file is saved. Keep it — and the password — somewhere safe.

The password is required: your backup still holds settings like resolver addresses,
so the file is encrypted end to end and is never readable in the clear. Do this after
any big change, and keep a recent copy before upgrading.

> **Keep the password.** There is no password recovery. Without it, the backup cannot be
> restored — so store it the way you store any other important secret.

## Restore a backup

You can restore in two places:

- **During first-run setup**: choose *Restore a backup*, create your admin account,
  then pick the file and enter its password. First-run setup is only available from
  the local network; through a reverse proxy it is refused unless
  `JUSTDNS_TRUST_PROXY_SETUP=true` is set.
- **On a running instance**: under **Settings** → **Backup & restore**, use **Restore
  from backup**, pick the file, enter the password it was downloaded with and confirm.

Restore replaces your current settings, lists, rewrites, address objects, devices,
groups, schedules, user accounts and JustConnect with the file's contents. Afterwards
the passwords and second factors from the backup apply. The account that runs the
restore keeps its current password, second factor and administrator role, so you never
lock yourself out. An older backup without accounts or
JustConnect leaves both as they are. JustDNS checks that the file is
actually a JustDNS backup and refuses anything else; a wrong password is reported as
such, and nothing is changed. If any part fails to apply, everything is rolled back to
the state before the restore. The values left out of the file (webhook URL, metrics
token) keep their current values, and the node keeps its own automatic backup
configuration.

In a [high-availability](high-availability.md) cluster with a main node, restore on
the main node: a follower refuses it, and from the main node the restored
configuration syncs to every node.

## Automatic backup to a network share

Under **Settings** → **Backup & restore**, **Automatic backup** stores an encrypted
backup on a Samba (SMB) or NFS share on a schedule, with nothing to mount. Open **Edit
target and access** to set the **Protocol**, **Host**, **Share** (for NFS the export
path), an optional **Subfolder**, for Samba the **User**, **Password** and **Domain**
(an empty user means guest access; NFS grants access by the node's IP), the **Backup
password** the files are encrypted with, the **Interval (hours)** (24 by default) and
the **Retention (copies)** (14 by default). **Test connection** writes and removes a
small probe file, **Back up now** runs a backup at once, and **Save connection** stores
the settings. Switch the card on to start the schedule; it is off by default. The card
shows the last backup, the interval, the retention and the last error.

> **Not every build ships NFS.** When your version does not include it, the interface
> offers only **Samba** and says so: *NFS is not available in this version. Back up
> over Samba/SMB here, which practically every NAS supports.* If a node still has NFS
> selected, the card points that out and you switch to Samba, otherwise automatic
> backups will fail.

The files are the same format as a manual download (`justdns-backup-<date>-<time>.jdbak`)
and restore the same way. Older copies are pruned to the retention count, but only after
the new copy is complete on the share. A failed scheduled run is retried after 30
minutes, then after twice as long each time, never later than the regular interval.

In a high-availability cluster only one node writes the scheduled backup, so the history
on the share is not cut short: the main node, or, without a main node, the member with
the lowest node id among the nodes that synced within the last day.

## Good to know

- A backup from an older version still restores on a newer one. An older, unencrypted
  backup (from before this feature) still restores too — leave the password empty for it.
- Everything takes effect live after a restore — no restart needed.
- The one-click [update](updates.md) writes its own encrypted backup to
  `/data/backups` before it runs.

---

## For the technically curious

The backup is a single versioned JSON envelope (`app`/`kind`/`version`) so a restore
can reject a foreign or future-format file before touching anything. Before it leaves
the server that envelope is sealed: the password is stretched with **Argon2id** (a
memory-hard KDF, so guessing is slow even with a GPU) into a 32-byte key, and the JSON
is encrypted with **ChaCha20-Poly1305**. The file on disk is `MAGIC("JDBAK1") || salt ||
nonce || ciphertext || tag` — the salt makes every download's key unique, and the
Poly1305 tag means a tampered or truncated file is rejected rather than half-restored.
The server detects the magic on restore and asks for the password; a file without it is
treated as a legacy plaintext backup, so older exports keep working. New sections —
address objects, devices, groups, schedules, were added with defaults, so an older
backup that lacks them still restores (the missing parts simply come back empty). On
restore, every store is snapshotted first; rewrites are applied first because they
validate as they are stored, groups are restored together with the devices that
reference them, and each piece takes effect live via the same on-change path the UI
uses. A failure on any step puts every store back to its snapshot. The accounts, the
certificates and the query log on the target are left untouched.

The automatic backup runs in userspace: SMB through `smbclient` (credentials in a
short-lived owner-only file, never on the command line; a run that hangs is killed after
10 minutes), NFS in-process through libnfs. Each upload goes to `<name>.part` first and is
renamed once complete, then its size on the share is checked against the sealed file;
only then are older copies pruned, and leftover `.part` files from an interrupted run are
removed. A broken transfer therefore never replaces a good backup.

All of this state lives on the `/data` volume, with the at-rest key on its own `/keys`
volume (see [encryption at rest](secrets-at-rest.md)); those two volumes are what
survives an image update, so a backup is your off-box copy of that state.
