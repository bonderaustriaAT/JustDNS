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
put_file() {
  _dst="$1"
  _tmp="$(mktemp "$UPDATE_DIR/.tmp.XXXXXX")"
  cat > "$_tmp"
  chmod 0644 "$_tmp"
  mv -f "$_tmp" "$_dst"
}

json_str() { printf '%s' "$1" | sed 's/\\/\\\\/g; s/"/\\"/g; s/\t/ /g' | tr -d '\000-\010\012-\037'; }

write_status() {
  _phase="$1"; _msg="${2:-}"
  put_file "$UPDATE_DIR/status.json" <<EOF
{"phase":"$(json_str "$_phase")","message":"$(json_str "$_msg")","targetVersion":"$(json_str "${TARGET:-}")","updatedAtMs":$(now_ms)}
EOF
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
  echo "$1" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?$'
}

version_now() {
  [ -r /usr/share/justdns/version ] && cat /usr/share/justdns/version || echo ""
}

asset_url() {
  echo "$BASE_URL/$1/justdns-$1-linux-$ARCH.tar.gz"
}

have_asset() {
  curl -fsSLI --max-time 20 "$(asset_url "$1")" >/dev/null 2>&1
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
  command -v curl >/dev/null 2>&1 || add_problem "curl is missing, the updater cannot fetch a release"
  [ -w "$(dirname "$BIN")" ] || add_problem "$(dirname "$BIN") is not writable"
  systemctl is-enabled "$SERVICE" >/dev/null 2>&1 || add_warning "$SERVICE is not enabled, it will not come back after a reboot"

  # 300 MB is roughly four times the unpacked tarball, enough headroom for the
  # download, the unpacked copy and the kept previous binary.
  free_kb="$(df -Pk "$WORK" | awk 'NR==2 {print $4}')"
  [ "${free_kb:-0}" -ge 307200 ] || add_problem "less than 300 MB free in $WORK"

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
  rm -f "$STATE_FILE"
  [ "$phase" = swapping ] || return 0
  if [ "$(version_now)" = "$TARGET" ] && wait_healthy; then
    write_status done "resumed after an interrupted swap"
  elif rollback; then
    write_status rolled_back "swap was interrupted, went back to the previous version"
  else
    write_status failed "swap was interrupted and no previous binary was kept"
  fi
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
  # Same refusal as the sidecar: no silent downgrade.
  if [ -n "$current" ] && [ "$(printf '%s\n%s\n' "$current" "$TARGET" | sort -V | tail -1)" = "$current" ]; then
    write_status failed "refusing to go back from $current to $TARGET"
    return 0
  fi

  write_status pulling "fetching $TARGET"
  dl="$WORK/dl"
  rm -rf "$dl"; mkdir -p "$dl"
  if ! curl -fsSL --max-time 900 -o "$dl/asset.tar.gz" "$(asset_url "$TARGET")"; then
    write_status failed "could not fetch the release asset for $ARCH"
    return 0
  fi
  if ! tar -xzf "$dl/asset.tar.gz" -C "$dl"; then
    write_status failed "the release asset is not a readable archive"
    return 0
  fi
  src="$dl/justdns-$TARGET-linux-$ARCH"
  if [ ! -x "$src/install.sh" ] || [ ! -f "$src/SHA256SUMS" ]; then
    write_status failed "the release asset is incomplete"
    return 0
  fi
  if ! ( cd "$src" && sha256sum -c SHA256SUMS --quiet ); then
    write_status failed "checksum mismatch, nothing was changed"
    return 0
  fi

  write_status recreating "installing $TARGET"
  save_state swapping
  if ( cd "$src" && ./install.sh >"$WORK/install.log" 2>&1 ); then
    rm -f "$STATE_FILE"
    if wait_healthy && [ "$(version_now)" = "$TARGET" ]; then
      write_status done "running $TARGET"
    elif rollback; then
      write_status rolled_back "$TARGET did not come up, went back to $current"
    else
      write_status failed "$TARGET did not come up and no previous binary was kept"
    fi
  else
    rm -f "$STATE_FILE"
    if rollback; then
      write_status rolled_back "install failed, went back to $current"
    else
      write_status failed "install failed, see $WORK/install.log"
    fi
  fi
  rm -rf "$dl"
}

# The support bundle picks the log up from here.
publish_log() {
  journalctl -u justdns-updater -n 400 --no-pager 2>/dev/null \
    | put_file "$UPDATE_DIR/updater.log" || true
}

# A symlinked update directory would let anything that can write the data
# directory redirect these files; refuse rather than follow it.
[ -L "$UPDATE_DIR" ] && { echo "$UPDATE_DIR is a symlink; refusing to run" >&2; exit 1; }
# Both sides write here: the app places requests, this service places status.
# The updater runs as root and the app as its own user, so the directory has to
# belong to that user, not to root, or the app cannot file a request at all.
mkdir -p "$UPDATE_DIR"
if id "$SVC_USER" >/dev/null 2>&1; then
  chown "$SVC_USER" "$UPDATE_DIR"
  chmod 0750 "$UPDATE_DIR"
fi

touch "$BEAT_ON"
beat_loop &
trap 'rm -f "$BEAT_ON"' EXIT INT TERM

recover_swap

while :; do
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
