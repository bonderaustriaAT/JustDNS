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
