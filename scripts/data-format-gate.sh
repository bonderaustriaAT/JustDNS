#!/usr/bin/env bash
# Tor 1: schnelle Riegel um die Daten auf der Platte. Kein Docker, kein Netz,
# Sekunden. Laeuft bei jedem Pull Request und noch einmal im Release-Lauf, dort
# gegen das vorige Tag. Jede Regel hier verliess sich vorher darauf, dass jemand
# CONTRIBUTING.md liest; ab hier bricht der Lauf ab, wenn sie gebrochen wird.
#
#   bash scripts/data-format-gate.sh <basis-ref>
#
# Geprueft wird der Diff <basis-ref>..HEAD.
set -euo pipefail

BASE="${1:?usage: data-format-gate.sh <base-ref>}"
BASELINES=crates/justdns-web/src/upgrade-baselines.txt
UPGRADE_RS=crates/justdns/src/upgrade.rs
DUCK_RS=crates/justdns-store/src/duck.rs
TEST_SH=scripts/upgrade-test.sh

fail() { printf 'FEHLER: %s\n' "$*" >&2; FAILED=1; }
note() { printf '  %s\n' "$*"; }
FAILED=0

git rev-parse --verify --quiet "$BASE" >/dev/null || {
  printf 'FEHLER: Basis-Ref %s ist nicht da (fetch-depth/fetch-tags?)\n' "$BASE" >&2
  exit 1
}

changed=$(git diff --name-only "$BASE..HEAD")
at_base() { git show "$BASE:$1" 2>/dev/null || true; }

# --- 1. Stufenliste: nur ergaenzen -------------------------------------------
# Eine entfernte oder umgeschriebene Stufe nimmt alten Installationen den
# geprueften Weg nach oben, und zwar unbemerkt: die App bietet dann einen
# Sprung an, den niemand gefahren ist.
versions() { grep -vE '^[[:space:]]*(#|$)' | sed 's/[[:space:]]//g' | grep -v '^$' || true; }
old_steps=$(at_base "$BASELINES" | versions)
new_steps=$( [ -f "$BASELINES" ] && versions < "$BASELINES" || true)

if [ -n "$old_steps" ] && [ -z "$new_steps" ]; then
  fail "$BASELINES ist weg oder leer"
elif [ -n "$old_steps" ]; then
  # Die alten Zeilen muessen Anfang der neuen Liste sein, Zeichen fuer Zeichen.
  count=$(printf '%s\n' "$old_steps" | wc -l)
  head_new=$(printf '%s\n' "$new_steps" | head -n "$count")
  if [ "$head_new" != "$(printf '%s\n' "$old_steps")" ]; then
    fail "Stufen wurden geaendert oder entfernt. Erlaubt ist nur Anhaengen."
    note "vorher: $(printf '%s' "$old_steps" | tr '\n' ' ')"
    note "jetzt:  $(printf '%s' "$new_steps" | tr '\n' ' ')"
  fi
fi

# Form und Reihenfolge, auch wenn die Datei neu ist.
if [ -n "$new_steps" ]; then
  bad=$(printf '%s\n' "$new_steps" | grep -vxE 'v[0-9]+\.[0-9]+\.[0-9]+' || true)
  [ -z "$bad" ] || fail "Stufen sind keine vX.Y.Z-Releases: $(printf '%s' "$bad" | tr '\n' ' ')"
  sorted=$(printf '%s\n' "$new_steps" | sort -Vu)
  [ "$sorted" = "$(printf '%s\n' "$new_steps")" ] ||
    fail "Stufen sind nicht aufsteigend oder doppelt"
fi

# --- 2. Datenformat hoch ohne neue Stufe -------------------------------------
# Ein hoeheres DATA_FORMAT heisst: aeltere Releases koennen diese Daten nicht
# mehr lesen. Dann MUSS dieses Release ein Pflichthalt werden, sonst bietet die
# App weiter den direkten Sprung an und der Nutzer landet im Marker-Stopp.
old_format=$(at_base "$UPGRADE_RS" | grep -oE 'DATA_FORMAT: u32 = [0-9]+' | grep -oE '[0-9]+$' || true)
new_format=$(grep -oE 'DATA_FORMAT: u32 = [0-9]+' "$UPGRADE_RS" | grep -oE '[0-9]+$' || true)
if [ -n "$old_format" ] && [ -n "$new_format" ] && [ "$old_format" != "$new_format" ]; then
  added=$(printf '%s\n' "$new_steps" | wc -l)
  before=$( [ -n "$old_steps" ] && printf '%s\n' "$old_steps" | wc -l || echo 0)
  if [ "$added" -le "$before" ]; then
    fail "DATA_FORMAT $old_format -> $new_format, aber keine neue Stufe in $BASELINES."
    note "Dieses Release wird ein Pflichthalt: Version als letzte Zeile anhaengen."
  else
    note "DATA_FORMAT $old_format -> $new_format mit neuer Stufe: ok"
  fi
fi

# --- 3. Migrationen: nur ergaenzen -------------------------------------------
# Eine geloeschte oder umgeschriebene Migration laesst alte Datenbanken ohne
# die Spalte dastehen. Der Fehler zeigt sich erst beim Nutzer, nie hier.
mig_lines() { grep -oE 'ALTER TABLE [^;"]+;' || true; }
old_mig=$(at_base "$DUCK_RS" | mig_lines | sed 's/[[:space:]]\+/ /g' | sort -u)
new_mig=$(mig_lines < "$DUCK_RS" | sed 's/[[:space:]]\+/ /g' | sort -u)
if [ -n "$old_mig" ]; then
  gone=$(comm -23 <(printf '%s\n' "$old_mig") <(printf '%s\n' "$new_mig") || true)
  if [ -n "$gone" ]; then
    fail "Migrationen entfernt oder umgeschrieben in $DUCK_RS:"
    printf '%s\n' "$gone" | while IFS= read -r line; do note "$line"; done
    note "Migrationen bleiben stehen, auch wenn sie laengst gelaufen sind."
  fi
fi

# --- 4. Neue Daten ohne Pruefung ---------------------------------------------
# Wer etwas Neues auf die Platte schreibt, muss es in seed/verify eintragen,
# sonst prueft die Kette genau das nicht. Das kann kein Skript entscheiden,
# darum wird eine Antwort verlangt: entweder upgrade-test.sh angefasst oder im
# Commit begruendet.
data_paths='crates/justdns/src/upgrade.rs
crates/justdns-store/src/duck.rs
crates/justdns-store/src/lib.rs
crates/justdns-config/src
crates/justdns-auth/src'
touched=""
while IFS= read -r path; do
  [ -n "$path" ] || continue
  hit=$(printf '%s\n' "$changed" | grep -F "$path" || true)
  [ -z "$hit" ] || touched="$touched$hit
"
done <<< "$data_paths"

if [ -n "$touched" ]; then
  if printf '%s\n' "$changed" | grep -qx "$TEST_SH"; then
    note "Datenschicht angefasst, $TEST_SH ebenfalls: ok"
  elif git log --format='%B' "$BASE..HEAD" | grep -qiE '^Daten-Check:'; then
    note "Datenschicht angefasst, Begruendung im Commit: ok"
  else
    fail "Datenschicht angefasst, aber $TEST_SH unveraendert:"
    printf '%s' "$touched" | while IFS= read -r line; do [ -n "$line" ] && note "$line"; done
    note "Entweder seed/verify dort erweitern, oder eine Zeile"
    note "'Daten-Check: <Begruendung>' in den Commit schreiben."
  fi
fi

if [ "$FAILED" = 0 ]; then
  echo "data-format-gate: ok (Stufen: $(printf '%s' "$new_steps" | tr '\n' ' '))"
  exit 0
fi
echo "data-format-gate: durchgefallen" >&2
exit 1
