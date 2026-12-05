#!/usr/bin/env bash
# Unit-Tests fuer deploy/updater/prune.awk: docker-images-Zeilen rein, zu
# loeschende Referenzen raus. Kein Docker noetig. Usage: scripts/updater-prune-test.sh
set -euo pipefail

AWK_FILE="$(dirname "$0")/../deploy/updater/prune.awk"
FAILS=0

# check <name> <cur> <keep> <input> <erwartet>
check() {
  got=$(printf '%s' "$4" | awk -v repo=r/justdns -v cur="$2" -v keep="$3" -f "$AWK_FILE" | sort)
  want=$(printf '%s' "$5" | sort)
  if [ "$got" = "$want" ]; then
    echo "ok   $1"
  else
    echo "FAIL $1" >&2
    printf 'want:\n%s\ngot:\n%s\n' "$want" "$got" >&2
    FAILS=$((FAILS + 1))
  fi
}

LIST='v0.57.0-rc10 aaa
v0.57.0-rc9 bbb
v0.57.0-rc8 ccc
v0.56.0 ddd
<none> eee
<none> fff
<none> aaa
latest ggg
'

check "after update: new + given predecessor stay" v0.57.0-rc10 v0.57.0-rc9 "$LIST" 'r/justdns:v0.57.0-rc8
r/justdns:v0.56.0
eee
fff
r/justdns:latest'

check "start: predecessor = highest below running" v0.57.0-rc10 "" "$LIST" 'r/justdns:v0.57.0-rc8
r/justdns:v0.56.0
eee
fff
r/justdns:latest'

check "running rc9: rc8 stays, newer rc10 goes" v0.57.0-rc9 "" "$LIST" 'r/justdns:v0.57.0-rc10
r/justdns:v0.56.0
eee
fff
r/justdns:latest'

check "stable sorts above its rcs" v0.57.0 "" "v0.57.0 x1
v0.57.0-rc10 x2
v0.56.0 x3
" 'r/justdns:v0.56.0'

check "running without version: highest version stays" latest "" "$LIST" 'r/justdns:v0.57.0-rc9
r/justdns:v0.57.0-rc8
r/justdns:v0.56.0
eee
fff'

check "oldest running: nothing below, rest goes" v0.56.0 "" "$LIST" 'r/justdns:v0.57.0-rc10
r/justdns:v0.57.0-rc9
r/justdns:v0.57.0-rc8
eee
fff
r/justdns:latest'

check "untagged copy of a kept image stays" v0.57.0-rc10 v0.57.0-rc9 "v0.57.0-rc10 aaa
<none> aaa
<none> bbb
" 'bbb'

check "same untagged ID listed twice: removed once" v1.0.0 "" "v1.0.0 a
<none> z
<none> z
" 'z'

check "rc10 counts above rc9, not as text" v0.57.0 "" "v0.57.0 s
v0.57.0-rc9 r9
v0.57.0-rc10 r10
" 'r/justdns:v0.57.0-rc9'

check "empty list" v1.0.0 "" "" ''

if [ "$FAILS" -gt 0 ]; then
  echo "$FAILS failed" >&2
  exit 1
fi
echo "all passed"
