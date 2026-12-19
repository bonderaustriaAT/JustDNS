#!/bin/sh
# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Removes the service and the program. Data, settings and the at-rest key stay:
# delete /var/lib/justdns, /var/lib/justdns-keys and /etc/justdns by hand once
# you are sure.
set -eu

[ "$(id -u)" = 0 ] || { echo "run as root (sudo ./uninstall.sh)" >&2; exit 1; }

systemctl disable --now justdns-updater 2>/dev/null || true
systemctl disable --now justdns 2>/dev/null || true
rm -f /etc/systemd/system/justdns.service /etc/systemd/system/justdns-updater.service
systemctl daemon-reload

rm -f /usr/local/bin/justdns /usr/local/bin/justdns.prev
rm -rf /usr/share/justdns /usr/local/lib/justdns /var/lib/justdns-update

echo "Service and program removed."
echo "Kept: /var/lib/justdns (data), /var/lib/justdns-keys (key), /etc/justdns (settings), /var/log/justdns"
