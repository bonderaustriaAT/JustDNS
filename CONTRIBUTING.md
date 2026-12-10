# Contributing

## License and sign-off

Contributions are accepted under the [AGPL-3.0-or-later](LICENSE) license.
The project uses the [Developer Certificate of Origin](https://developercertificate.org/):
sign off every commit with

    git commit -s

which appends a `Signed-off-by` trailer confirming you may submit the work
under the project license.

## Development

Requires a Rust toolchain (edition 2024, rustc >= 1.85) with `rustfmt` and
`clippy`, plus pnpm for the web UI.

Before opening a pull request:

    cargo fmt --all
    cargo clippy --all-targets --all-features -- -D warnings
    cargo test --all

Keep commits small and focused. Write tests first for the blocklist parser,
the policy resolver and the cache logic.

## On-disk data and updates

An install may sit on a very old version and update straight to the newest one,
so every change to a file on the data volume has to stay readable for a release
that never saw it, and the way up has to stay proven. The rules:

- **Add fields, never repurpose them.** A new field carries
  `#[serde(default)]`; an existing field keeps its meaning forever. Changing
  what a name means makes an old file load as nonsense without an error.
- **Rename with `#[serde(alias = "oldName")]`, not with a one-shot rewrite.**
  The alias keeps working for every file ever written; a rewrite only works for
  installs that happen to pass through the release containing it.
- **Never delete a migration.** The imperative migrations (shape detection like
  plaintext to sealed, `migrate_hosts`) run on every start and are idempotent.
  A removed one takes the way up from anyone who skipped that release.
- **Bump `DATA_FORMAT`** (`crates/justdns/src/upgrade.rs`) when a change makes
  files unreadable for older releases. The marker makes an older build refuse to
  start on newer data instead of overwriting it.
- **Add a step to `crates/justdns-web/src/upgrade-baselines.txt`** when a
  release should become a mandatory stop on the way up. Steps are added, never
  removed or rewritten: the app only offers jumps that start at or above the
  last step, and the CI proves step to step
  (`.github/workflows/upgrade-chain.yml`) and last step to each new release
  (`.github/workflows/upgrade-test.yml`). The chain run also starts the older
  image again on the data the newer one wrote, so the updater's fall back to the
  old container stays provable and not just assumed.
- **Extend `scripts/upgrade-test.sh`** when a release starts storing something
  new that users would miss. `seed` writes it on the old version, `verify`
  demands it back on the new one; what the old release does not know is skipped,
  not failed.

None of these rules relies on someone remembering them. Each one is a check that
turns a run red, and the four gates below are the whole process:

**Gate 1, every pull request** (`.github/workflows/data-gate.yml`, seconds, no
Docker and no UI build). `scripts/data-format-gate.sh` compares the branch with
its base and fails when a step was removed or rewritten, when `DATA_FORMAT` was
bumped without a new step in the same change, when a migration was deleted or
edited, or when the data layer was touched while `scripts/upgrade-test.sh` stayed
as it was. The last one takes an answer instead of a change: a commit line
`Daten-Check: <reason>` says that nothing new is stored, and the reason stays in
the history.

**Gate 2, every release tag** (`.github/workflows/upgrade-test.yml`). The upgrade
test runs from *every* step in the list, plus from the previous tag, each with
real images and real data, and starts the old image again afterwards. A jump the
app offers is therefore measured against this build, not assumed. A new step
brings its own run along, because the matrix comes from the list.

**Gate 3, every release tag** (`release-gate` in `.github/workflows/image.yml`).
Both changelogs must carry this version, the data gate runs again against the
previous tag, and every step image must still be in the registry. This gate is
the one that reaches users: the app only offers a tag whose `image.yml` run
finished green (`release_runs` in `crates/justdns-web/src/update.rs`), so a red
gate keeps the release out of every update check, even though the image is
already pushed.

**Gate 4, weekly** (`schedule` in `.github/workflows/upgrade-chain.yml`). The
whole chain step to step, plus a rotating quarter of the samples *between* the
steps (`scripts/upgrade-test.sh samples`: the last stable release of each minor
below the floor) onto the current stable. This is what notices decay without
anybody touching the repository, a step image dropped from the registry above
all. A red weekly run opens an issue, since nobody watches a schedule.

**A change that cannot be undone** goes into `one-way` in
`scripts/upgrade-test.sh` with the reason, the way v0.37.0 did (configuration,
accounts and backups became encrypted, so nothing older starts on that data).
Below such a boundary the chain and the release test demand a working fall back
to the old image; across it they skip that check and name the boundary, and the
guides say that the way back is the pre-update backup. Without the entry the
chain stays red forever and the gate stops meaning anything.

What none of this covers: a fault that only shows at real data volumes, data a
release stores without extending `seed`/`verify` (gate 1 asks, it cannot know),
and an image that disappears between the release and a user's update (gate 4
notices, it cannot prevent).
