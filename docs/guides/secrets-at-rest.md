# Encryption at rest

*A German version of this guide is in [secrets-at-rest.de.md](secrets-at-rest.de.md).*

JustDNS keeps a few secrets on its data volume: the account list (password hashes,
TOTP secrets, recovery codes), the settings with their secret parts (a notification
webhook or bot token, the metrics token, the passwords of the automatic backup), and,
if you use a [high-availability](high-availability.md) cluster, the shared sync key,
which alone unlocks the peer API and its credential snapshot. The files that hold
them (`auth.json`, `config.json` and `ha.json`) are **encrypted on disk** as a whole,
so a copied data volume, a backup or a VM snapshot is useless to whoever holds it
without the key.

There is **nothing to switch on and nothing to configure.** It happens by itself.

## What this protects — and what it doesn't

Encryption at rest defends your secrets when the **data** is taken: someone copies the
`/data` volume, lifts a backup archive, or clones the disk or VM. All they get is
ciphertext.

It does **not** defend a fully compromised, running server. A live JustDNS has to read
its own key unattended to start without you typing a passphrase, so an attacker who
already has root on the running host can read it too. Guarding against that would mean
entering a secret on every boot — which we deliberately avoid, because it would turn a
routine restart or one-click update into a lockout waiting to happen. The realistic
threat for a self-hosted box is a stolen volume or backup, and that is exactly what
this closes.

## The key, and the one thing to remember

The encryption key is a random value generated the first time JustDNS starts. It
lives in **its own volume** (`/keys`), separate from your data — that separation is the
whole point, so that a copied data volume does not also hand over the key.

> **Back up the key, separately from your data.** If you lose the key, the encrypted
> files cannot be read — the account list and settings are gone, and you would start
> over with a fresh admin account. The official `docker compose` install keeps the key
> in a named volume (`justdns-keys`) that survives updates, so in normal operation you
> never touch it. Just include that volume in whatever you use to back the box up —
> and keep that backup somewhere apart from the data backup, or storing them together
> undoes the separation.

## Upgrading

When a release that encrypts these files first starts on older data, it reads your
existing plaintext `auth.json`, `config.json` and `ha.json`, writes them back
**encrypted**, and carries on. You do nothing, and nothing about how you log in or use
the dashboard changes.

This is a one-way step. An **older** JustDNS build without encryption at rest cannot
read the encrypted files, so do not roll a node's image back that far without also
restoring a pre-upgrade backup. In a [high-availability](high-availability.md) cluster
each node encrypts its own files independently; the upgrade needs no coordination
there.

## Older installs: no `/keys` in the compose file

Compose files from before the separate key volume mount only the data volume. The image
then creates `/keys` as an **anonymous** volume: while the container keeps running all is
well, but a `docker compose down` followed by `docker compose up -d` mounts a fresh, empty
`/keys`. The key is still in the old anonymous volume, JustDNS cannot find it and refuses
to start with

```
master.key missing at /keys/master.key, but /data/config.json is sealed with it;
restore it from backup or the old /keys volume
```

The updater sorts this out by itself, with nothing for you to do. As soon as it sees a
`/keys` mount that no compose file names, it writes it into the `docker-compose.override.yml`
next to your compose file, the same way it does for the ports. For an anonymous volume it
first copies the contents into the named volume `justdns-keys`; a bind or a named volume is
only pinned down, there is nothing to copy. Nothing is ever copied over something that is
already there, and the key at the target is checked against the original: if `justdns-keys`
already holds a **different** key, because a second JustDNS on the same host created it,
the updater stops and writes nothing. Give that second instance a volume name of its own
with `JUSTDNS_KEYS_VOLUME` in that case. The old volume is left where it is either way. The
sidecar's log carries one line about it, starting with `keys:`.

From then on the key survives every `docker compose down && up -d`. An override file you
created or extended yourself is never touched; add the mount by hand in that case:

```yaml
services:
  justdns:
    volumes:
      - "justdns-keys:/keys"
volumes:
  justdns-keys:
    name: justdns-keys
```

**Is the node already stopped with the message above?** Then the key sits in the old
anonymous volume. Here is how to find it and put it back. The commands use the updater's
own image, which is already on the host, so nothing has to be pulled:

```sh
IMG=$(docker inspect justdns-updater --format '{{.Config.Image}}')
# Which volume holds a master.key? Read only.
for v in $(docker volume ls -q); do
  docker run --rm --entrypoint /bin/sh -v "$v":/v:ro "$IMG" -c 'test -f /v/master.key' \
    2>/dev/null && echo "$v"
done
```

More than one hit means more than one instance. Take the volume that belongs to your stack
and do not mix the two. Then copy the volume you found and compare the result:

```sh
docker volume create justdns-keys
docker run --rm --entrypoint /bin/sh -v <volume-you-found>:/from:ro -v justdns-keys:/to "$IMG" -c '
  test -f /to/master.key || cp -a /from/master.key /to/master.key
  for f in /from/.*.sealed; do [ -f "$f" ] && cp -a "$f" /to/; done
  cmp /from/master.key /to/master.key && echo "keys identical"'
```

If that prints `keys identical`, put the mount into the compose file or the override as
shown above and run `docker compose up -d`.

## For the technically curious

The key is a 32-byte random master key, generated with the system CSPRNG on first boot
and written to `JUSTDNS_SECRET_KEY_PATH` (the image sets this to `/keys/master.key`) with owner-only
permissions, flushed to disk before use. From it, each secret file derives its own
subkey with **HKDF-SHA256** under a per-file label (`auth-v1`, `config-v1`, `ha-v1`), so
no two files share the exact key. The payload is sealed with **ChaCha20-Poly1305**; the
on-disk envelope is `magic || nonce (12 bytes) || ciphertext || tag`, with a fresh
random nonce per write.

Loading the account list and the settings is **fail-closed**: a file that carries the
sealed magic but will not decrypt (a missing or wrong key, or a tampered file) is
reported as an error and the node refuses to start, rather than being mistaken for "no
accounts" and silently starting empty, which would hand control to whoever reached the
setup screen first. A legacy plaintext file (no magic) is read once and immediately
rewritten sealed, which is the transparent upgrade above. The HA state is handled
gently instead: an `ha.json` that will not open is kept as `ha.json.bad-<time>` (so the
node id, key and ledger can still be recovered by hand) and HA starts switched off,
while DNS and the dashboard keep running.

**Sealed markers.** Once the account list has been stored encrypted, JustDNS leaves two
small marker files: `auth.json.sealed` next to the account file and `.auth-v1.sealed` in
the key directory. If a plaintext `auth.json` shows up after that (for example one
swapped in from an old copy), the node refuses to start instead of accepting it as the
account list. To migrate a plaintext account file on purpose, start once with
`JUSTDNS_ALLOW_PLAINTEXT_MIGRATION=true`.

Everything is keyed off the file on disk, so the mechanism is independent of the HA
sync (whose peer transport has its own, separate encryption keyed by the cluster's
shared key).

If you run JustDNS without the official compose file — a bare `docker run`, say — mount
a persistent volume at `/keys` yourself (`-v justdns-keys:/keys`). Without it, the key
would be lost each time the container is recreated. JustDNS checks this before it
starts: if `master.key` is missing but `config.json` or `auth.json` is already sealed, it
does **not** create a new key (a new key could never open those files, and the next save
would overwrite them). It stops with a clear message instead ("master.key missing at …,
but … is sealed with it; restore it from backup or the old /keys volume"). Mounting the
original key volume, or restoring `master.key` from its backup, recovers it.
