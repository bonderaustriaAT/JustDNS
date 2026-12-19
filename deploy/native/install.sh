#!/bin/sh
# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Installs JustDNS natively (systemd, no container), e.g. in a Debian LXC.
# Run from the unpacked tarball: sudo ./install.sh
#
# Safe to run again on a newer tarball: that replaces the binary, the unit and
# the bundled databases, and leaves /var/lib/justdns, /etc/justdns/env and the
# at-rest key untouched.
#
# Unpack somewhere only root can write (/root, or a directory with mode 0700).
# From a world-writable place like /tmp a local user could swap files between
# the checksum test and the copies below.
set -eu

BIN_DIR=/usr/local/bin
SHARE_DIR=/usr/share/justdns
CONF_DIR=/etc/justdns
LIB_DIR=/usr/local/lib/justdns
LIBEXEC_DIR=/usr/local/lib/justdns
DATA_DIR=/var/lib/justdns
KEY_DIR=/var/lib/justdns-keys
LOG_DIR=/var/log/justdns
UNIT=/etc/systemd/system/justdns.service
UPDATER_UNIT=/etc/systemd/system/justdns-updater.service
USER=justdns

SRC="$(cd "$(dirname "$0")" && pwd)"

[ "$(id -u)" = 0 ] || { echo "run as root (sudo ./install.sh)" >&2; exit 1; }
command -v systemctl >/dev/null 2>&1 || { echo "systemd not found; this installer targets a systemd host" >&2; exit 1; }
[ -f "$SRC/justdns" ] || { echo "justdns binary missing next to this script" >&2; exit 1; }

# Verify the tarball against its own checksum file before touching the system.
if [ -f "$SRC/SHA256SUMS" ] && command -v sha256sum >/dev/null 2>&1; then
  ( cd "$SRC" && sha256sum -c SHA256SUMS --quiet ) || { echo "checksum mismatch; aborting" >&2; exit 1; }
else
  echo "note: no checksum verification (SHA256SUMS or sha256sum missing)"
fi

upgrade=no
[ -x "$BIN_DIR/justdns" ] && upgrade=yes

if ! id "$USER" >/dev/null 2>&1; then
  useradd --system --home-dir "$DATA_DIR" --shell /usr/sbin/nologin "$USER"
fi

install -d -m 0750 -o "$USER" -g "$USER" "$DATA_DIR" "$LOG_DIR"
# The app files update requests here and the updater answers in the same place.
install -d -m 0750 -o "$USER" -g "$USER" "$DATA_DIR/update"
# The service creates the at-rest key on first boot, so this directory belongs
# to it, not to root. Kept apart from the data directory on purpose.
install -d -m 0700 -o "$USER" -g "$USER" "$KEY_DIR"
install -d -m 0750 -o root -g "$USER" "$CONF_DIR"
install -d -m 0755 "$SHARE_DIR/geoip" "$LIBEXEC_DIR"

# Keep the previous binary so the updater (and a human) can roll back. The
# version file goes with it: rolling back the program alone would leave the
# dashboard reporting a version that is not installed, and the updater would
# then refuse both a retry and the way back.
if [ "$upgrade" = yes ]; then
  # Only when the program really differs, otherwise a second run with the same
  # tarball would overwrite the fallback with the very version it falls back from.
  if ! cmp -s "$SRC/justdns" "$BIN_DIR/justdns"; then
    cp -p "$BIN_DIR/justdns" "$BIN_DIR/justdns.prev"
    [ -f "$SHARE_DIR/version" ] && cp -p "$SHARE_DIR/version" "$SHARE_DIR/version.prev"
  fi
fi
install -m 0755 "$SRC/justdns" "$BIN_DIR/justdns.new"
mv -f "$BIN_DIR/justdns.new" "$BIN_DIR/justdns"

# The NFS backup transport links libnfs.so.13. The binary is built on Debian 12,
# Debian 13 ships a different SONAME, so the matching object travels with the
# tarball instead of coming from apt. It goes into its own directory and the unit
# points LD_LIBRARY_PATH at it: that leaves the system-wide linker cache alone,
# so no ldconfig and no write access to /etc is needed.
if [ -d "$SRC/lib" ]; then
  install -d -m 0755 "$LIB_DIR/lib"
  cp -a "$SRC/lib/." "$LIB_DIR/lib/"
fi

[ -d "$SRC/geoip" ] && cp -a "$SRC/geoip/." "$SHARE_DIR/geoip/"
[ -f "$SRC/version" ] && install -m 0644 "$SRC/version" "$SHARE_DIR/version"

# Settings the operator may have edited are never overwritten.
if [ -f "$CONF_DIR/env" ]; then
  echo "keeping $CONF_DIR/env (compare against env.example for new settings)"
else
  install -m 0640 -o root -g "$USER" "$SRC/env.example" "$CONF_DIR/env"
fi
install -m 0644 "$SRC/env.example" "$CONF_DIR/env.example"

install -m 0644 "$SRC/justdns.service" "$UNIT"

# The updater is optional: without it the dashboard only reports a new version
# and the operator runs install.sh of the newer tarball by hand.
if [ -f "$SRC/updater.sh" ] && [ "${JUSTDNS_WITH_UPDATER:-yes}" = yes ]; then
  # Atomic on purpose: the running updater reads its own script from disk as it
  # goes, so overwriting in place could corrupt the process mid-update. A
  # rename leaves the old inode to the running shell and the new file to the
  # next start, which the updater triggers itself once it is idle.
  _tmp="$(mktemp "$LIBEXEC_DIR/.updater.XXXXXX")"
  cat "$SRC/updater.sh" > "$_tmp"
  chmod 0755 "$_tmp"
  mv -f "$_tmp" "$LIBEXEC_DIR/updater.sh"
  install -m 0644 "$SRC/justdns-updater.service" "$UPDATER_UNIT"
  install -d -m 0750 -o root -g "$USER" /var/lib/justdns-update
  with_updater=yes
else
  with_updater=no
fi

systemctl daemon-reload

# Port 53 is the usual collision in a fresh LXC. Report it, decide nothing: a
# host may legitimately run its own resolver on another address. On an update the
# listener is our own service, and warning about it would be wrong, so the check
# only runs on a first install.
if [ "$upgrade" != yes ] \
  && { ss -lnu 2>/dev/null | grep -q ':53 ' || ss -lnt 2>/dev/null | grep -q ':53 '; }; then
  echo
  echo "WARNING: something already listens on port 53."
  if systemctl is-active --quiet systemd-resolved 2>/dev/null; then
    echo "  systemd-resolved is running. To hand port 53 over:"
    echo "    mkdir -p /etc/systemd/resolved.conf.d"
    echo "    printf '[Resolve]\\nDNSStubListener=no\\n' > /etc/systemd/resolved.conf.d/justdns.conf"
    echo "    systemctl restart systemd-resolved"
  fi
  echo "  JustDNS will fail to bind until that address is free."
  echo
fi

# The image installs curl and smbclient into its runtime, so both features work
# there out of the box. A bare LXC has neither, and a feature that silently does
# nothing is worse than one that is missing, so they are pulled in here as well.
# JUSTDNS_SKIP_DEPS=yes leaves the system alone, for hosts without apt or where
# packages are managed elsewhere.
need=
command -v smbclient >/dev/null 2>&1 || need="$need smbclient"
if [ "$with_updater" = yes ] && ! command -v curl >/dev/null 2>&1; then
  need="$need curl"
fi
if [ -n "$need" ] && [ "${JUSTDNS_SKIP_DEPS:-no}" != yes ] \
  && command -v apt-get >/dev/null 2>&1; then
  echo "installing what the backup and update features need:$need"
  # Never fatal: a missing package costs one feature, a failed install must not
  # cost the whole installation.
  DEBIAN_FRONTEND=noninteractive apt-get update -qq >/dev/null 2>&1 || true
  # shellcheck disable=SC2086
  DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends $need >/dev/null 2>&1 || true
fi
command -v smbclient >/dev/null 2>&1 \
  || echo "note: smbclient is missing; scheduled backups to an SMB share need it (apt install smbclient)"
if [ "$with_updater" = yes ] && ! command -v curl >/dev/null 2>&1; then
  echo "note: curl is missing; one-click updates need it (apt install curl)"
fi

systemctl enable justdns

# `enable --now` alone would leave a running service on the old binary, which is
# still the one in memory. An update therefore restarts and checks the result.
if [ "$upgrade" = yes ] && systemctl is-active --quiet justdns; then
  systemctl restart justdns
else
  systemctl start justdns
fi

# `is-active` alone says nothing here: the unit is Type=simple with
# Restart=always, so a binary that exits at once still reports active for a
# moment and then flaps. A healthy service is active, in substate running, and
# has stopped collecting restarts.
healthy() {
  [ "$(systemctl show justdns -p ActiveState --value)" = active ] || return 1
  [ "$(systemctl show justdns -p SubState --value)" = running ] || return 1
  _n="$(systemctl show justdns -p NRestarts --value)"
  sleep 3
  [ "$(systemctl show justdns -p ActiveState --value)" = active ] || return 1
  [ "$(systemctl show justdns -p NRestarts --value)" = "$_n" ]
}

i=0
while [ $i -lt 8 ]; do
  healthy && break
  i=$((i + 1)); sleep 2
done

if ! healthy; then
  echo >&2
  echo "JustDNS did not come up. See: journalctl -u justdns -n 30" >&2
  if [ "$upgrade" = yes ]; then
    echo "To go back to the previous version:" >&2
    echo "  cp -p $BIN_DIR/justdns.prev $BIN_DIR/justdns" >&2
    echo "  cp -p $SHARE_DIR/version.prev $SHARE_DIR/version" >&2
    echo "  systemctl restart justdns" >&2
  fi
  exit 1
fi

# Never restarted from here: during a one-click update this very script runs
# from inside the updater, and a restart would kill the update halfway.
if [ "$with_updater" = yes ]; then
  systemctl enable justdns-updater >/dev/null 2>&1 || true
  if ! systemctl is-active --quiet justdns-updater; then
    # Never fatal: the main service is already healthy at this point, and a
    # failing updater must not make a one-click update roll itself back.
    systemctl start justdns-updater || echo "note: the updater did not start, see journalctl -u justdns-updater" >&2
  fi
fi

echo
if [ "$upgrade" = yes ]; then
  echo "JustDNS updated and restarted. Previous binary kept as $BIN_DIR/justdns.prev"
  if [ "$with_updater" = yes ]; then
    echo "  the updater keeps running; its own unit was refreshed and applies on its next restart"
  fi
else
  echo "JustDNS installed."
  echo "  data:     $DATA_DIR"
  echo "  settings: $CONF_DIR/env"
  echo "  key:      $KEY_DIR/master.key (created on first boot, back it up separately)"
fi
[ "$with_updater" = yes ] && echo "  updater:  systemctl status justdns-updater"
echo "  status:   systemctl status justdns"
echo "  web UI:   http://<this host>:8080"
