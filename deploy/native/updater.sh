#!/bin/sh
# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The native updater loop, counterpart to deploy/updater/entrypoint.sh for an
# install without containers. It speaks exactly the same file protocol under
# <data>/update/, so the dashboard needs no change: heartbeat, pre-flight check,
# and the update itself all cross as small JSON files, and only a version string
# ever comes from the app.
#
# Update = Asset holen, Pruefsumme vergleichen, install.sh des neuen Tarballs
#   laufen lassen (tauscht das Binary, haelt das vorige als justdns.prev,
#   startet den Dienst neu). Fehlschlag: justdns.prev zurueck, Dienst neu.
#
# The download target is fixed here, never taken from the request: a
# compromised app can pick the version, not the source.
set -eu

DATA_DIR="${JUSTDNS_DATA_DIR:-/var/lib/justdns}"
UPDATE_DIR="$DATA_DIR/update"
REPO="${JUSTDNS_UPDATE_REPO:-bonderaustriaAT/justdns}"
# Where the assets come from. Set by the operator, never by the app: a mirror or
# an air-gapped copy is a deliberate local decision, a request is not.
BASE_URL="${JUSTDNS_UPDATE_BASE_URL:-https://github.com/$REPO/releases/download}"
SERVICE="${JUSTDNS_SERVICE:-justdns}"
SVC_USER="${JUSTDNS_USER:-justdns}"
BIN="${JUSTDNS_BIN:-/usr/local/bin/justdns}"
INTERVAL="${JUSTDNS_UPDATE_POLL:-10}"
case "$INTERVAL" in
  ''|*[!0-9]*) INTERVAL=10 ;;
esac
[ "$INTERVAL" -lt 1 ] && INTERVAL=10
WORK="${JUSTDNS_UPDATE_WORK:-/var/lib/justdns-update}"
STATE_FILE="$WORK/swap-state.json"
BEAT_ON="$WORK/beat-on"
ARCH="$(uname -m)"
case "$ARCH" in
  x86_64) ARCH=amd64 ;;
  aarch64) ARCH=arm64 ;;
esac

mkdir -p "$WORK"

SELF="${0}"
self_stamp() { stat -c '%Y:%s' "$SELF" 2>/dev/null || echo unknown; }
SELF_AT_START="$(self_stamp)"

now_ms() { echo $(($(date +%s) * 1000)); }

# mktemp follows no symlink and rename replaces one instead of following it, so
# neither side can be tricked into writing somewhere else.
# Returns non-zero instead of ending the service: a full disk must not take the
# updater down in the middle of an update, where the status report is the only
# thing the dashboard has to go on.
put_file() {
  _dst="$1"
  _tmp="$(mktemp "$UPDATE_DIR/.tmp.XXXXXX" 2>/dev/null)" || return 1
  if ! cat > "$_tmp"; then
    rm -f "$_tmp"
    return 1
  fi
  chmod 0644 "$_tmp" 2>/dev/null || true
  mv -f "$_tmp" "$_dst" || { rm -f "$_tmp"; return 1; }
}

json_str() {
  printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g' | tr '\t\n\r' '   ' \
    | tr -d '\000-\010\013\014\016-\037'
}

write_status() {
  _phase="$1"; _msg="${2:-}"
  put_file "$UPDATE_DIR/status.json" <<EOF
{"phase":"$(json_str "$_phase")","message":"$(json_str "$_msg")","targetVersion":"$(json_str "${TARGET:-}")","updatedAtMs":$(now_ms)}
EOF
  :
}

# The app judges freshness by the file's mtime, not by its content, so the
# heartbeat has to be rewritten, not merely left in place. It runs in its own
# process: a download or a restart wait must not look like a dead updater.
beat_loop() {
  while [ -f "$BEAT_ON" ]; do
    if systemctl is-enabled "$SERVICE" >/dev/null 2>&1 || systemctl is-active "$SERVICE" >/dev/null 2>&1; then
      put_file "$UPDATE_DIR/updater.json" <<EOF
{"ts":$(now_ms),"features":["rc","check","selfupdate","log"]}
EOF
    fi
    sleep "$INTERVAL"
  done
}

# Same grammar the sidecar enforces: the version decides the asset name, so it
# must not be able to carry a path or a host.
valid_version() {
  case "$1" in
    *[!a-z0-9.-]*) return 1 ;;
  esac
  printf '%s' "$1" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?$'
}

# Sortierschluessel wie im Sidecar; ein Release ohne -rc steht ueber seinen rcs.
# `sort -V` taugt hier nicht: es stellt v1.1.0-rc5 ueber v1.1.0 und wuerde den
# normalen Weg vom letzten rc auf das Stable als Rueckschritt ablehnen.
ver_key() {
  printf '%s' "$1" | sed -E 's/^v//; s/-rc/ /' | awk '{
    split($1, p, "."); rc = ($2 == "") ? 99999 : $2;
    printf "k%05d%05d%05d%05d\n", p[1], p[2], p[3], rc }'
}

# 0, wenn $1 aelter als $2 ist (beide gueltig).
ver_lt() {
  valid_version "$1" && valid_version "$2" || return 1
  awk -v a="$(ver_key "$1")" -v b="$(ver_key "$2")" 'BEGIN { exit !(a < b) }'
}

# Leerzeichen und Zeilenenden weg: ein CR aus einer Bearbeitung unter Windows
# wuerde sonst jeden Versionsvergleich unten fehlschlagen lassen.
version_now() {
  if [ -r /usr/share/justdns/version ]; then
    tr -d '[:space:]' < /usr/share/justdns/version
  else
    printf ''
  fi
}

asset_url() {
  echo "$BASE_URL/$1/justdns-$1-linux-$ARCH.tar.gz"
}

sums_url() {
  echo "$BASE_URL/$1/SHA256SUMS"
}

# A plain http mirror takes away the only thing that makes the download
# trustworthy, so it needs a second, deliberate switch.
base_url_ok() {
  case "$BASE_URL" in
    https://*) return 0 ;;
  esac
  [ "${JUSTDNS_UPDATE_INSECURE:-0}" = 1 ]
}

have_asset() {
  curl -fsSL --max-time 20 -o /dev/null -r 0-0 "$(asset_url "$1")" >/dev/null 2>&1
}

# The pre-flight check the dashboard asks for before it offers the button.
process_check() {
  req="$UPDATE_DIR/check-request.json"
  run="$UPDATE_DIR/check-request.running"
  [ -f "$req" ] || return 0
  mv -f "$req" "$run" 2>/dev/null || return 0

  token="$(sed -n 's/.*"token"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$run" | tr -cd 'A-Za-z0-9_.:-' | cut -c1-64)"
  TARGET="$(sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$run")"

  problems=""
  warnings=""
  add_problem() { problems="$problems${problems:+,}\"$(json_str "$1")\""; }
  add_warning() { warnings="$warnings${warnings:+,}\"$(json_str "$1")\""; }

  valid_version "$TARGET" || add_problem "invalid version"
  base_url_ok || add_problem "the release mirror is not https (set JUSTDNS_UPDATE_INSECURE=1 to accept it)"
  command -v curl >/dev/null 2>&1 || add_problem "curl is missing, the updater cannot fetch a release"
  [ -w "$(dirname "$BIN")" ] || add_problem "$(dirname "$BIN") is not writable"
  systemctl is-enabled "$SERVICE" >/dev/null 2>&1 || add_warning "$SERVICE is not enabled, it will not come back after a reboot"

  # 300 MB is roughly four times the unpacked tarball, enough headroom for the
  # download, the unpacked copy and the kept previous binary.
  for area in "$WORK" "$(dirname "$BIN")" /usr/share/justdns; do
    [ -d "$area" ] || continue
    free_kb="$(df -Pk "$area" 2>/dev/null | awk 'NR==2 {print $4}')"
    if [ -z "$free_kb" ]; then
      add_warning "cannot tell how much space is free in $area"
    elif [ "$free_kb" -lt 307200 ]; then
      add_problem "less than 300 MB free in $area"
    fi
  done

  if [ -z "$problems" ] && ! have_asset "$TARGET"; then
    add_problem "no asset for $ARCH in release $TARGET"
  fi

  ok=true; [ -n "$problems" ] && ok=false
  put_file "$UPDATE_DIR/check.json" <<EOF
{"token":"$(json_str "$token")","targetVersion":"$(json_str "$TARGET")","ok":$ok,"problems":[$problems],"warnings":[$warnings],"container":"$(json_str "$SERVICE.service")","api":"systemd $(systemctl --version | awk 'NR==1 {print $2}')","networks":[],"checkedAtMs":$(now_ms)}
EOF
  rm -f "$run"
}

save_state() {
  cat > "$STATE_FILE.tmp" <<EOF
{"phase":"$1","version":"$(json_str "${TARGET:-}")","atMs":$(now_ms)}
EOF
  mv -f "$STATE_FILE.tmp" "$STATE_FILE"
}

# Program and version file travel together, otherwise the dashboard keeps
# reporting the version that failed and no further update is accepted.
rollback() {
  [ -x "$BIN.prev" ] || return 1
  cp -p "$BIN.prev" "$BIN.rollback" && mv -f "$BIN.rollback" "$BIN"
  if [ -f /usr/share/justdns/version.prev ]; then
    cp -p /usr/share/justdns/version.prev /usr/share/justdns/version.rollback \
      && mv -f /usr/share/justdns/version.rollback /usr/share/justdns/version
  fi
  systemctl restart "$SERVICE" || true
  return 0
}

# Active is worthless on its own: the unit is Type=simple with Restart=always,
# so a binary that exits immediately still reports active between restarts. A
# service counts as healthy when it is active, in substate running, and takes no
# further restarts across a few seconds.
healthy_once() {
  [ "$(systemctl show "$SERVICE" -p ActiveState --value)" = active ] || return 1
  [ "$(systemctl show "$SERVICE" -p SubState --value)" = running ] || return 1
  _n="$(systemctl show "$SERVICE" -p NRestarts --value)"
  sleep 4
  [ "$(systemctl show "$SERVICE" -p ActiveState --value)" = active ] || return 1
  [ "$(systemctl show "$SERVICE" -p SubState --value)" = running ] || return 1
  [ "$(systemctl show "$SERVICE" -p NRestarts --value)" = "$_n" ]
}

wait_healthy() {
  i=0
  while [ "$i" -lt 12 ]; do
    healthy_once && return 0
    i=$((i + 1)); sleep 2
  done
  return 1
}

# A tarball that was already unpacked when the updater died: finish or undo it,
# so a half-done swap never sits there silently.
recover_swap() {
  [ -f "$STATE_FILE" ] || return 0
  TARGET="$(sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$STATE_FILE")"
  phase="$(sed -n 's/.*"phase"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$STATE_FILE")"
  case "$phase" in
    swapping|recovering) ;;
    *) rm -f "$STATE_FILE"; return 0 ;;
  esac
  # Not deleted yet: dying again inside the wait below would otherwise lose the
  # knowledge that a swap was left half done, and a broken binary would stay.
  save_state recovering
  if [ "$(version_now)" = "$TARGET" ] && wait_healthy; then
    write_status done "resumed after an interrupted swap"
  elif rollback; then
    write_status rolled_back "swap was interrupted, went back to the previous version"
  else
    write_status failed "swap was interrupted and no previous binary was kept"
  fi
  rm -f "$STATE_FILE"
}

process_request() {
  req="$UPDATE_DIR/request.json"
  [ -f "$req" ] || return 0
  TARGET="$(sed -n 's/.*"version"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$req")"
  # Consume first, so a bad request never loops forever.
  rm -f "$req"

  write_status checking "checking $TARGET"
  if ! valid_version "$TARGET"; then
    write_status failed "invalid version"
    return 0
  fi
  current="$(version_now)"
  if [ -n "$current" ] && [ "$current" = "$TARGET" ]; then
    write_status done "already on $TARGET"
    return 0
  fi
  # Same refusal as the sidecar, with the same escape hatch for an operator who
  # knowingly wants to go back.
  if [ -n "$current" ] && ! ver_lt "$current" "$TARGET" \
     && [ "${JUSTDNS_UPDATE_ALLOW_DOWNGRADE:-0}" != 1 ]; then
    write_status failed "refusing to go back from $current to $TARGET"
    return 0
  fi

  if ! base_url_ok; then
    write_status failed "the release mirror is not https"
    return 0
  fi

  write_status pulling "fetching $TARGET"
  dl="$WORK/dl"
  rm -rf "$dl"; mkdir -p "$dl"
  asset="justdns-$TARGET-linux-$ARCH.tar.gz"
  if ! curl -fsSL --max-time 900 -o "$dl/$asset" "$(asset_url "$TARGET")"; then
    write_status failed "could not fetch the release asset for $ARCH"
    rm -rf "$dl"
    return 0
  fi
  # The checksum list published next to the assets, not the one inside the
  # archive: whoever can swap the archive can recompute the list it carries.
  if ! curl -fsSL --max-time 120 -o "$dl/SHA256SUMS" "$(sums_url "$TARGET")"; then
    write_status failed "no published checksum list for $TARGET"
    rm -rf "$dl"
    return 0
  fi
  want="$(sed -n "s|^\([0-9a-f]\{64\}\)  \.\{0,2\}/\{0,1\}$asset\$|\1|p" "$dl/SHA256SUMS" | head -1)"
  have="$(sha256sum "$dl/$asset" | cut -d' ' -f1)"
  if [ -z "$want" ] || [ "$want" != "$have" ]; then
    write_status failed "checksum mismatch against the published list, nothing was changed"
    rm -rf "$dl"
    return 0
  fi

  # Only now unpack, and only entries below the expected directory: no absolute
  # path, no parent reference, no link that could write outside.
  top="justdns-$TARGET-linux-$ARCH"
  if tar -tzf "$dl/$asset" \
       | grep -qvE "^$top(/|\$)"; then
    write_status failed "the release asset has unexpected entries"
    rm -rf "$dl"
    return 0
  fi
  if ! tar -xzf "$dl/$asset" -C "$dl" --no-same-owner --no-same-permissions; then
    write_status failed "the release asset is not a readable archive"
    rm -rf "$dl"
    return 0
  fi
  src="$dl/$top"
  if [ ! -f "$src/install.sh" ] || [ ! -f "$src/justdns" ] || [ ! -f "$src/version" ]; then
    write_status failed "the release asset is incomplete"
    rm -rf "$dl"
    return 0
  fi
  chmod 0755 "$src/install.sh"
  # The list inside the archive still gets checked: it covers the single files
  # that install.sh is about to copy.
  if ! ( cd "$src" && sha256sum -c SHA256SUMS --quiet ); then
    write_status failed "checksum mismatch inside the archive, nothing was changed"
    rm -rf "$dl"
    return 0
  fi

  write_status recreating "installing $TARGET"
  save_state swapping
  if ( cd "$src" && ./install.sh >"$WORK/install.log" 2>&1 ); then
    rm -f "$STATE_FILE"
    # Version file only counts when the archive carried one; install.sh treats it
    # as optional, so a missing file must not roll back a healthy service.
    if wait_healthy && { [ ! -f "$src/version" ] || [ "$(version_now)" = "$TARGET" ]; }; then
      write_status done "running $TARGET"
    elif rollback; then
      write_status rolled_back "$TARGET did not come up, went back to $current"
    else
      write_status failed "$TARGET did not come up and no previous binary was kept"
    fi
  else
    rm -f "$STATE_FILE"
    # Die Installationsausgabe gehoert ins Journal: updater.log ist eine Kopie
    # davon, und nur das landet im Diagnose-Paket. Ohne diese Zeilen bliebe der
    # eigentliche Grund allein im Arbeitsverzeichnis des Containers liegen.
    echo "install failed, last lines of install.log:"
    tail -n 20 "$WORK/install.log" 2>/dev/null | sed 's/^/  install: /'
    if rollback; then
      write_status rolled_back "install failed, went back to $current"
    else
      write_status failed "install failed, see $WORK/install.log"
    fi
  fi
  rm -rf "$dl"
  publish_log now
}

# The support bundle picks the log up from here. Rewritten at most every few
# minutes, or right after a phase changed; every round would be 8600 writes a day
# for a file nobody reads in between.
LOG_AT=0
publish_log() {
  _now="$(date +%s)"
  if [ "${1:-}" != now ] && [ $((_now - LOG_AT)) -lt 300 ]; then
    return 0
  fi
  LOG_AT="$_now"
  journalctl -u justdns-updater -n 400 --no-pager 2>/dev/null \
    | put_file "$UPDATE_DIR/updater.log" || true
}

# Both sides write here: the app places requests, this service places status.
# The directory is created by install.sh and belongs to the service user, so the
# app can file a request at all. This service deliberately does NOT create or
# chown it: the data directory belongs to the app, so it could put a symlink
# here, and a root chown following that link would hand it any directory on the
# system. Refuse instead, and say so.
update_dir_sane() {
  [ -d "$UPDATE_DIR" ] && [ ! -L "$UPDATE_DIR" ]
}

if ! update_dir_sane; then
  echo "$UPDATE_DIR is missing or not a plain directory; run install.sh" >&2
  exit 1
fi

# Leftovers from a process that died mid-step. A stale check-request.running
# would otherwise block every later pre-flight check for good, because the app
# does not file a new one while it is there, and it also blocks this service
# from restarting into a newer version of itself.
housekeeping() {
  find "$UPDATE_DIR" -maxdepth 1 -name '.tmp.*' -mmin +10 -delete 2>/dev/null || true
  if [ -f "$UPDATE_DIR/check-request.running" ]; then
    if [ -z "$(find "$UPDATE_DIR" -maxdepth 1 -name 'check-request.running' -mmin -10 2>/dev/null)" ]; then
      echo "dropping a stale check-request.running"
      rm -f "$UPDATE_DIR/check-request.running"
    fi
  fi
}

touch "$BEAT_ON"
beat_loop &
BEAT_PID=$!
# The handler has to end the process itself: in POSIX sh a trap returns to the
# loop, so `systemctl stop` would otherwise wait out its whole timeout while the
# heartbeat is already gone and requests are still being served.
cleanup() { rm -f "$BEAT_ON"; kill "$BEAT_PID" 2>/dev/null || true; }
trap 'cleanup' EXIT
trap 'cleanup; exit 0' INT TERM

housekeeping
recover_swap

while :; do
  update_dir_sane || { echo "$UPDATE_DIR is no longer a plain directory" >&2; exit 1; }
  process_check
  process_request
  publish_log

  # An update replaces this script too. Restart only when nothing is in flight:
  # systemd brings the new one straight back, and a request that arrives
  # meanwhile simply waits in the file, which is how the protocol expects it.
  if [ "$(self_stamp)" != "$SELF_AT_START" ] \
     && [ ! -f "$UPDATE_DIR/request.json" ] \
     && [ ! -f "$UPDATE_DIR/check-request.json" ] \
     && [ ! -f "$UPDATE_DIR/check-request.running" ]; then
    echo "updater script changed, restarting into the new one"
    exit 0
  fi

  sleep "$INTERVAL"
done
