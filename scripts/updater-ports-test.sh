#!/bin/sh
# Unit-Tests fuer die Port-Funktionen aus deploy/updater/entrypoint.sh: der Block
# wird aus der Datei ausgeschnitten und mit Stubs geladen, kein Docker noetig.
# Usage: scripts/updater-ports-test.sh [pfad/zu/entrypoint.sh]
set -eu

SRC="${1:-$(dirname "$0")/../deploy/updater/entrypoint.sh}"
TMP=$(mktemp -d)
UPDATE_DIR="$TMP/update"
mkdir -p "$UPDATE_DIR"
COMPOSE_FILE="$TMP/docker-compose.yml"
# Der ausgeschnittene Block enthaelt auch die Override-Funktionen.
OVERRIDE_FILE="$TMP/docker-compose.override.yml"
SERVICE=justdns
FAILS=0

ok() { echo "ok   $1"; }
bad() { echo "FAIL $1" >&2; FAILS=$((FAILS + 1)); }
eq() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got [$2], want [$3]"; fi; }

# Stubs fuer die Umgebung des Sidecars.
put_file() { _t="$UPDATE_DIR/.t.$$"; cat > "$_t" && mv -f "$_t" "$1"; }
has_compose() { [ -f "$COMPOSE_FILE" ]; }

# Nur die Port-Funktionen laden.
sed -n '/^WANT_PORTS=/,/^# Compose-Datei an den Klon angleichen/p' "$SRC" \
  | sed '$d' > "$TMP/fns.sh"
grep -q 'busy_port()' "$TMP/fns.sh" || { echo "cut failed: busy_port missing" >&2; exit 1; }
. "$TMP/fns.sh"

: > "$COMPOSE_FILE"

# 1: ohne Ablehnungen alle drei, in der Reihenfolge der Wunschliste
eq "1 all three wanted" "$(wanted_ports | tr '\n' ' ')" "80 443 9443 "
if command -v jq >/dev/null 2>&1; then
  eq "1 json" "$(ports_json)" '["80","443","9443"]'
else
  echo "skip 1 json (no jq here)"
fi

# 2: abgelehnter Port fliegt raus, der Rest bleibt
decline_port 80
eq "2 declined 80 is gone" "$(wanted_ports | tr '\n' ' ')" "443 9443 "
eq "2 file holds only 80" "$(cat "$UPDATE_DIR/ports-declined" | tr '\n' ' ')" "80 "
decline_port 80
eq "2 declining twice does not duplicate" "$(wc -l < "$UPDATE_DIR/ports-declined" | tr -d ' ')" "1"

# 3: alle abgelehnt -> leere Liste, gueltiges JSON
decline_port 443
decline_port 9443
eq "3 nothing left" "$(wanted_ports | tr '\n' ' ')" ""
if command -v jq >/dev/null 2>&1; then
  eq "3 empty json" "$(ports_json)" '[]'
else
  echo "skip 3 json (no jq here)"
fi
rm -f "$UPDATE_DIR/ports-declined"

# 4: network_mode host in der Compose-Datei -> keine Ports
printf 'services:\n  justdns:\n    network_mode: "host"\n' > "$COMPOSE_FILE"
eq "4 host network: no ports" "$(wanted_ports | tr '\n' ' ')" ""
: > "$COMPOSE_FILE"

# 5: ohne Compose-Datei trotzdem Ports (docker run)
rm -f "$COMPOSE_FILE"
eq "5 no compose file: still ports" "$(wanted_ports | tr '\n' ' ')" "80 443 9443 "
: > "$COMPOSE_FILE"

# 6: busy_port liest die Portnummer aus der Docker-Meldung
err='driver failed programming external connectivity on endpoint justdns: Bind for 0.0.0.0:443 failed: port is already allocated'
eq "6 reads 443 from the message" "$(busy_port "$err" "80 443 9443")" "443"
err80='Bind for 0.0.0.0:80 failed: port is already allocated'
eq "6 reads 80" "$(busy_port "$err80" "80 443 9443")" "80"
err9443='Bind for 0.0.0.0:9443 failed: port is already allocated'
eq "6 reads 9443, not 443" "$(busy_port "$err9443" "80 443 9443")" "9443"
eq "6 ipv6 form" "$(busy_port 'Bind for [::]:9443 failed' "9443")" "9443"

# 7: Port aus der Meldung gehoert nicht zu diesem Versuch -> optionale zuerst
eq "7 unrelated port: optional first" "$(busy_port 'Bind for 0.0.0.0:8080 failed' "80 443 9443")" "80"
eq "7 dashboard port last" "$(busy_port 'something went wrong' "9443")" "9443"
eq "7 443 before 9443" "$(busy_port 'no port here' "443 9443")" "443"
eq "7 nothing left" "$(busy_port 'no port here' "")" ""

# 8: alter Marker wird zu 80/443, 9443 bekommt eine neue Chance
DASH_PORT=9443
: > "$UPDATE_DIR/no-blockpage-ports"
migrate_ports_marker > /dev/null
eq "8 marker gone" "$([ -f "$UPDATE_DIR/no-blockpage-ports" ] && echo yes || echo no)" "no"
eq "8 declined 80 and 443" "$(cat "$UPDATE_DIR/ports-declined" | tr '\n' ' ')" "80 443 "
eq "8 dashboard port free again" "$(wanted_ports | tr '\n' ' ')" "9443 "

# 9: Marker neben bestehender Liste aendert die Liste nicht
printf '443\n' | put_file "$UPDATE_DIR/ports-declined"
: > "$UPDATE_DIR/no-blockpage-ports"
migrate_ports_marker > /dev/null
eq "9 existing list kept" "$(cat "$UPDATE_DIR/ports-declined" | tr '\n' ' ')" "443 "
eq "9 marker removed anyway" "$([ -f "$UPDATE_DIR/no-blockpage-ports" ] && echo yes || echo no)" "no"

# 10: die Automatik versucht jeden Port nur einmal
rm -f "$PORTFIX_TRIED"
eq "10 nothing tried yet" "$(portfix_pending "80 9443" | tr '
' ' ')" "80 9443 "
portfix_mark "9443"
eq "10 tried port is gone" "$(portfix_pending "80 9443" | tr '
' ' ')" "80 "
portfix_mark "9443"
eq "10 marking twice does not duplicate" "$(wc -l < "$PORTFIX_TRIED" | tr -d ' ')" "1"
portfix_mark "80 443"
eq "10 several at once" "$(cat "$PORTFIX_TRIED" | tr '
' ' ')" "443 80 9443 "
eq "10 all tried" "$(portfix_pending "80 443 9443" | tr '
' ' ')" ""

# 11: nach einem Update faengt die Automatik von vorn an
portfix_reset
eq "11 marker file gone" "$([ -f "$PORTFIX_TRIED" ] && echo yes || echo no)" "no"
eq "11 free again" "$(portfix_pending "80 9443" | tr '
' ' ')" "80 9443 "
portfix_reset
eq "11 reset twice is fine" "$([ -f "$PORTFIX_TRIED" ] && echo yes || echo no)" "no"

rm -rf "$TMP"
[ "$FAILS" = 0 ] && echo "all port function tests passed" || { echo "$FAILS failed" >&2; exit 1; }
