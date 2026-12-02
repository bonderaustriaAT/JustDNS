## Was / What

<!-- Was ändert sich und warum? Verlinke das Issue, z. B. "Fixes #123". -->
<!-- What changes and why? Link the issue, e.g. "Fixes #123". -->

## Daten und API / Data and API

<!-- Ändern sich Datenformat, Pfade, Konfiguration oder API? Läuft die Migration automatisch? Sonst "keine". -->
<!-- Do data format, paths, config or API change? Does migration run automatically? Otherwise "none". -->

## Tests

<!-- Was wurde wie getestet? Was ist offen? -->
<!-- What was tested and how? What is still open? -->

## Checkliste / Checklist

- [ ] `cargo fmt --all`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test --all`
- [ ] UI: `pnpm tsc --noEmit` (falls UI geändert / if the UI changed)
- [ ] Texte in `messages.ts` auf Deutsch und Englisch / UI strings in German and English
- [ ] Doku de/en angepasst (falls nötig) / docs de/en updated (if needed)
- [ ] `CHANGELOG.md` und `CHANGELOG.de.md`
- [ ] Commits mit Sign-off (`git commit -s`) / commits signed off
