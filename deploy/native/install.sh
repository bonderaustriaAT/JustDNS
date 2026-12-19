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
set -eu

BIN_DIR=/usr/local/bin
LIB_DIR=/usr/local/lib
SHARE_DIR=/usr/share/justdns
CONF_DIR=/etc/justdns
DATA_DIR=/var/lib/justdns
KEY_DIR=/var/lib/justdns-keys
LOG_DIR=/var/log/justdns
UNIT=/etc/systemd/system/justdns.service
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
# The service creates the at-rest key on first boot, so this directory belongs
# to it, not to root. Kept apart from the data directory on purpose.
install -d -m 0700 -o "$USER" -g "$USER" "$KEY_DIR"
install -d -m 0750 -o root -g "$USER" "$CONF_DIR"
install -d -m 0755 "$SHARE_DIR/geoip"

# Keep the previous binary so the updater (and a human) can roll back.
if [ "$upgrade" = yes ]; then
  cp -p "$BIN_DIR/justdns" "$BIN_DIR/justdns.prev"
fi
install -m 0755 "$SRC/justdns" "$BIN_DIR/justdns.new"
mv -f "$BIN_DIR/justdns.new" "$BIN_DIR/justdns"

# The NFS backup transport links libnfs.so.13. The binary is built on Debian 12,
# Debian 13 ships a different SONAME, so the matching object travels with the
# tarball instead of coming from apt.
if [ -d "$SRC/lib" ]; then
  cp -a "$SRC/lib/." "$LIB_DIR/"
  ldconfig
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
systemctl daemon-reload

# Port 53 is the usual collision in a fresh LXC. Report it, decide nothing: a
# host may legitimately run its own resolver on another address.
if ss -lnu 2>/dev/null | grep -q ':53 ' || ss -lnt 2>/dev/null | grep -q ':53 '; then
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

command -v smbclient >/dev/null 2>&1 || echo "note: smbclient is missing; scheduled backups to an SMB share need it (apt install smbclient)"

systemctl enable justdns

# `enable --now` alone would leave a running service on the old binary, which is
# still the one in memory. An update therefore restarts and checks the result.
if [ "$upgrade" = yes ] && systemctl is-active --quiet justdns; then
  systemctl restart justdns
else
  systemctl start justdns
fi

i=0
while [ $i -lt 10 ]; do
  systemctl is-active --quiet justdns && break
  i=$((i + 1)); sleep 1
done

if ! systemctl is-active --quiet justdns; then
  echo >&2
  echo "JustDNS did not come up. See: journalctl -u justdns -n 30" >&2
  if [ "$upgrade" = yes ]; then
    echo "To go back to the previous version:" >&2
    echo "  cp -p $BIN_DIR/justdns.prev $BIN_DIR/justdns && systemctl restart justdns" >&2
  fi
  exit 1
fi

echo
if [ "$upgrade" = yes ]; then
  echo "JustDNS updated and restarted. Previous binary kept as $BIN_DIR/justdns.prev"
else
  echo "JustDNS installed."
  echo "  data:     $DATA_DIR"
  echo "  settings: $CONF_DIR/env"
  echo "  key:      $KEY_DIR/master.key (created on first boot, back it up separately)"
fi
echo "  status:   systemctl status justdns"
echo "  web UI:   http://<this host>:8080"
