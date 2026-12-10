#!/bin/sh
# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Unit-Tests fuer die Override- und Schluessel-Funktionen aus
# deploy/updater/entrypoint.sh: der Block wird aus der Datei ausgeschnitten und
# mit Stubs geladen, kein Docker noetig.
# Usage: scripts/updater-keys-test.sh [pfad/zu/entrypoint.sh]
set -eu

SRC="${1:-$(dirname "$0")/../deploy/updater/entrypoint.sh}"
TMP=$(mktemp -d)
UPDATE_DIR="$TMP/update"
mkdir -p "$UPDATE_DIR"
COMPOSE_FILE="$TMP/docker-compose.yml"
OVERRIDE_FILE="$TMP/docker-compose.override.yml"
SERVICE=justdns
WANT_PORTS="80 443 9443"
DASH_PORT=9443
PORTS_DECLINED="$UPDATE_DIR/ports-declined"
WORK="$TMP/work"
mkdir -p "$WORK"
FAILS=0

ok() { echo "ok   $1"; }
bad() { echo "FAIL $1" >&2; FAILS=$((FAILS + 1)); }
eq() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1: got [$2], want [$3]"; fi; }
yes_no() { if [ "$1" = 0 ]; then echo yes; else echo no; fi; }

has_compose() { [ -f "$COMPOSE_FILE" ]; }
put_file() { _t="$UPDATE_DIR/.t.$$"; cat > "$_t" && mv -f "$_t" "$1"; }

# Override- und Schluessel-Funktionen laden (ohne die Docker-Teile zu rufen).
sed -n '/^# --- Override-Datei/,/^# prune_repo <repo>/p' "$SRC" | sed '$d' > "$TMP/fns.sh"
for f in own_override override_plain override_section render_override keys_mount anon_volume keys_in_files named_volume; do
  grep -q "^$f()" "$TMP/fns.sh" || { echo "cut failed: $f missing" >&2; exit 1; }
done
. "$TMP/fns.sh"

printf 'services:\n  justdns:\n    volumes:\n      - justdns-data:/data\n' > "$COMPOSE_FILE"

# 1: anonyme Volumes erkennen
anon=$(printf '%064d' 0 | tr 0 a)
eq "1 64 hex is anonymous" "$(yes_no "$(anon_volume "$anon" && echo 0 || echo 1)")" "yes"
eq "1 named volume is not" "$(yes_no "$(anon_volume justdns-keys && echo 0 || echo 1)")" "no"
eq "1 short hex is not" "$(yes_no "$(anon_volume abc123 && echo 0 || echo 1)")" "no"

# 2: /keys aus dem Container-JSON lesen (braucht jq, wie der Sidecar selbst)
# Git Bash schreibt "/keys" als jq-Argument in einen Windows-Pfad um. Mit
# abgeschalteter Umschreibung stimmen dafuer die Dateipfade nicht mehr, deshalb
# laufen die jq-Faelle im Testordner mit relativen Dateinamen.
if ! command -v jq >/dev/null 2>&1; then
  echo "skip 2 (no jq here)"
else
MSYS_NO_PATHCONV=1
MSYS2_ARG_CONV_EXCL='*'
export MSYS_NO_PATHCONV MSYS2_ARG_CONV_EXCL
here=$(pwd)
cd "$TMP"
printf '{"Mounts":[{"Type":"volume","Name":"justdns-data","Destination":"/data"},{"Type":"volume","Name":"%s","Destination":"/keys"}]}\n' "$anon" > c1.json
eq "2 anonymous key volume" "$(keys_mount c1.json | tr '\t' ' ')" "volume $anon"
# Der Tabulator selbst, von dem cut -f1/-f2 abhaengt.
eq "2 tab separated" "$(keys_mount c1.json | cut -f1)" "volume"
eq "2 second field" "$(keys_mount c1.json | cut -f2)" "$anon"
printf '{"Mounts":[{"Type":"bind","Source":"/srv/keys","Destination":"/keys"}]}\n' > c2.json
eq "2 bind mount" "$(keys_mount c2.json | cut -f1)" "bind"
eq "2 bind source" "$(keys_mount c2.json | cut -f2)" "/srv/keys"
printf '{"Mounts":[{"Type":"volume","Name":"justdns-data","Destination":"/data"}]}\n' > c3.json
eq "2 no key mount" "$(keys_mount c3.json)" ""
# Gegenprobe, damit ein stiller jq-Fehler nicht als Treffer durchgeht.
KEYS_DEST=/data
eq "2 same file finds /data" "$(keys_mount c3.json | cut -f2)" "justdns-data"
KEYS_DEST=/keys
cd "$here"
fi

# 3: /keys schon in der Compose-Datei -> nichts zu tun
eq "3 compose without keys" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "no"
printf 'services:\n  justdns:\n    volumes:\n      - justdns-data:/data\n      - justdns-keys:/keys\n' > "$COMPOSE_FILE"
eq "3 compose with keys" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "yes"
printf 'services:\n  justdns:\n    volumes:\n      - "justdns-keys:/keys:rw"\n' > "$COMPOSE_FILE"
eq "3 quoted with mode" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "yes"
printf 'services:\n  justdns:\n    volumes:\n      - justdns-data:/data\n' > "$COMPOSE_FILE"
eq "3 /mykeys is not /keys" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "no"

# 4: Override schreiben: Ports, dann den Schluessel dazu
write_override "80 443"
eq "4 ports written" "$(grep -c '^      - "' "$OVERRIDE_FILE")" "2"
eq "4 marker line" "$(head -n 1 "$OVERRIDE_FILE" | cut -d" " -f1-2)" "# justdns-updater:"
eq "4 ours and plain" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "yes"
render_override '' justdns-keys
eq "4 key line" "$(override_keys)" '      - "justdns-keys:/keys"'
eq "4 ports kept" "$(override_section ports | tr -d ' \n')" '-"80:80/tcp"-"443:443/tcp"'
eq "4 volume block" "$(grep -c '^  justdns-keys:$' "$OVERRIDE_FILE")" "1"
eq "4 still plain" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "yes"
eq "4 keys now expressed" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "yes"

# 5: weitere Ports kommen dazu, der Schluessel bleibt
write_override "9443"
eq "5 three ports" "$(grep -c '^      - "[0-9]' "$OVERRIDE_FILE")" "3"
eq "5 key line kept" "$(override_keys)" '      - "justdns-keys:/keys"'
eq "5 one volume block" "$(grep -c '^volumes:$' "$OVERRIDE_FILE")" "1"

# 6: bekannter Port wird nicht doppelt eingetragen
write_override "443"
eq "6 no duplicate" "$(grep -c '^      - "443:443/tcp"$' "$OVERRIDE_FILE")" "1"

# 7: Bind-Quelle statt Volume
rm -f "$OVERRIDE_FILE"
render_override '' /srv/justdns-keys
eq "7 bind line" "$(override_keys)" '      - "/srv/justdns-keys:/keys"'
eq "7 no volume block for a bind" "$(grep -c '^volumes:$' "$OVERRIDE_FILE" || true)" "0"
eq "7 plain" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "yes"

# 8: von Hand ergaenztes Override bleibt unangetastet
printf '# justdns-updater: ours\nservices:\n  justdns:\n    environment:\n      FOO: bar\n' > "$OVERRIDE_FILE"
eq "8 hand-edited is not plain" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "no"
printf '# someone else\nservices:\n  justdns:\n    ports:\n      - "80:80"\n' > "$OVERRIDE_FILE"
eq "8 foreign file is not ours" "$(yes_no "$(own_override && echo 0 || echo 1)")" "no"
before=$(cat "$OVERRIDE_FILE")
write_override "9443"
eq "8 foreign file untouched" "$(cat "$OVERRIDE_FILE")" "$before"

# 9: alter Marker gilt weiter als unserer, die Ports bleiben beim Umschreiben
printf '# justdns-blockpage-ports: old\nservices:\n  justdns:\n    ports:\n      - "80:80/tcp"\n' > "$OVERRIDE_FILE"
eq "9 old marker is ours" "$(yes_no "$(own_override && echo 0 || echo 1)")" "yes"
render_override '' justdns-keys
eq "9 old port kept" "$(override_section ports)" '      - "80:80/tcp"'
eq "9 key added" "$(override_keys)" '      - "justdns-keys:/keys"'
eq "9 new marker now" "$(head -n 1 "$OVERRIDE_FILE" | cut -d" " -f1-2)" "# justdns-updater:"

# 10: zweiter Dienst im Override -> von Hand, nicht anfassen
printf '# justdns-updater: ours\nservices:\n  justdns:\n    ports:\n      - "80:80/tcp"\n  other:\n    ports:\n      - "81:81/tcp"\n' > "$OVERRIDE_FILE"
eq "10 two services is not plain" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "no"

# 11: fremdes Volume unter volumes: -> nicht anfassen
printf '# justdns-updater: ours\nservices:\n  justdns:\n    volumes:\n      - "justdns-keys:/keys"\nvolumes:\n  justdns-keys:\n    name: justdns-keys\n  other:\n    name: other\n' > "$OVERRIDE_FILE"
eq "11 foreign volume is not plain" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "no"

# 12: der Dienstname aus der Datei bleibt, auch wenn SERVICE anders heisst
printf '# justdns-updater: ours\nservices:\n  dns-main:\n    ports:\n      - "80:80/tcp"\n' > "$OVERRIDE_FILE"
render_override '' justdns-keys
eq "12 service name kept" "$(grep -c '^  dns-main:$' "$OVERRIDE_FILE")" "1"


# 13: fremdes benanntes Volume bekommt seine Deklaration
rm -f "$OVERRIDE_FILE"
render_override '' mykeyvol
eq "13 key line" "$(override_keys)" '      - "mykeyvol:/keys"'
eq "13 declared" "$(grep -c '^  mykeyvol:$' "$OVERRIDE_FILE")" "1"
eq "13 name pinned" "$(grep -c '^    name: mykeyvol$' "$OVERRIDE_FILE")" "1"
eq "13 plain" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "yes"

# 14: Mount mit Modus bleibt beim Port-Nachtrag erhalten
printf '# justdns-updater: ours\nservices:\n  justdns:\n    volumes:\n      - "justdns-keys:/keys:ro"\nvolumes:\n  justdns-keys:\n    name: justdns-keys\n' > "$OVERRIDE_FILE"
eq "14 mode line is ours" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "yes"
eq "14 recognised as key line" "$(override_keys)" '      - "justdns-keys:/keys:ro"'
write_override "9443" > /dev/null
eq "14 mount kept" "$(override_keys)" '      - "justdns-keys:/keys:ro"'
eq "14 port added" "$(grep -c '^      - "9443:9443/tcp"$' "$OVERRIDE_FILE")" "1"
eq "14 declaration kept" "$(grep -c '^  justdns-keys:$' "$OVERRIDE_FILE")" "1"

# 15: eigene Port- und Volume-Zeilen des Nutzers gehen nicht verloren
printf '# justdns-updater: ours\nservices:\n  justdns:\n    ports:\n      - "127.0.0.1:8080:80"\n      - "3000-3005:3000-3005"\n      - "53:53/udp"\n    volumes:\n      - "/srv/custom:/custom"\n' > "$OVERRIDE_FILE"
eq "15 still ours" "$(yes_no "$(override_plain && echo 0 || echo 1)")" "yes"
write_override "9443" > /dev/null
eq "15 host-bound port kept" "$(grep -c '^      - "127.0.0.1:8080:80"$' "$OVERRIDE_FILE")" "1"
eq "15 range kept" "$(grep -c '^      - "3000-3005:3000-3005"$' "$OVERRIDE_FILE")" "1"
eq "15 udp kept" "$(grep -c '^      - "53:53/udp"$' "$OVERRIDE_FILE")" "1"
eq "15 own mount kept" "$(grep -c '^      - "/srv/custom:/custom"$' "$OVERRIDE_FILE")" "1"
eq "15 no declaration for a bind" "$(grep -c '^volumes:$' "$OVERRIDE_FILE" || true)" "0"
render_override '' justdns-keys
eq "15 mount kept next to the key" "$(grep -c '^      - "/srv/custom:/custom"$' "$OVERRIDE_FILE")" "1"
eq "15 key added" "$(override_keys)" '      - "justdns-keys:/keys"'

# 16: Quelle mit Anfuehrungszeichen wird abgelehnt statt eingebaut
rm -f "$OVERRIDE_FILE"
eq "16 refused" "$(yes_no "$(render_override '' 'bad"name' && echo 0 || echo 1)")" "no"
eq "16 nothing written" "$([ -f "$OVERRIDE_FILE" ] && echo yes || echo no)" "no"

# 17: leer rendern ergibt keine ungueltige Datei
eq "17 empty render refused" "$(yes_no "$(render_override '' '' && echo 0 || echo 1)")" "no"
eq "17 still no file" "$([ -f "$OVERRIDE_FILE" ] && echo yes || echo no)" "no"

# 18: /keys in weiteren Schreibweisen der Compose-Datei
printf 'services:\n  justdns:\n    volumes:\n      - type: volume\n        source: justdns-keys\n        target: /keys\n' > "$COMPOSE_FILE"
eq "18 long form" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "yes"
printf 'services:\n  justdns:\n    volumes:\n      - justdns-keys:/keys:Z\n' > "$COMPOSE_FILE"
eq "18 selinux mode" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "yes"
printf 'services:\n  justdns:\n    volumes_from:\n      - keeper\n' > "$COMPOSE_FILE"
eq "18 volumes_from" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "yes"
printf 'services:\n  justdns:\n    volumes:\n      - justdns-data:/data\n' > "$COMPOSE_FILE"
eq "18 plain data mount only" "$(yes_no "$(keys_in_files && echo 0 || echo 1)")" "no"

# 19: benannte Volumes von Pfaden unterscheiden
eq "19 name" "$(yes_no "$(named_volume justdns-keys && echo 0 || echo 1)")" "yes"
eq "19 absolute path" "$(yes_no "$(named_volume /srv/keys && echo 0 || echo 1)")" "no"
eq "19 relative path" "$(yes_no "$(named_volume ./keys && echo 0 || echo 1)")" "no"
eq "19 home path" "$(yes_no "$(named_volume '~/keys' && echo 0 || echo 1)")" "no"
eq "19 empty" "$(yes_no "$(named_volume '' && echo 0 || echo 1)")" "no"

# 20: dieselbe Warnung nur einmal
out=$( { keys_warn "same line"; keys_warn "same line"; keys_warn "other line"; } | wc -l | tr -d ' ')
eq "20 debounced" "$out" "2"

rm -rf "$TMP"
[ "$FAILS" = 0 ] && echo "all key and override tests passed" || { echo "$FAILS failed" >&2; exit 1; }
