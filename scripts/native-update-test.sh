#!/usr/bin/env bash
# Update- und Rollback-Test der nativen Installation (systemd, kein Container).
# Laeuft gegen zwei Wegwerf-LXC auf einem Proxmox-Host: einer baut die Tarballs
# und spielt die Release-Ablage, der andere wird installiert und aktualisiert.
# Bewusst nicht in GitHub Actions: der Pfad braucht systemd, Port 53 und echte
# Dienstbenutzer, und genau deren Zusammenspiel ist das, was hier schiefgeht.
#
# Usage: scripts/native-update-test.sh <command> [args]
#   all                       kompletter Durchlauf (Vorgabe)
#   prepare                   beide Container anlegen
#   build <image> <ver> [broken]   Tarball bauen und unter /srv/<ver> ablegen
#   serve                     HTTP-Ablage im Builder starten
#   install <ver>             Tarball im Ziel installieren und auf die Ablage zeigen
#   seed                      Admin anlegen, Rewrite und Geraet eintragen
#   verify                    Rewrite, Geraet und Schluessel unveraendert
#   update <ver>              Auftrag stellen und auf die Endphase warten
#   expect <phase> <ver>      letzte Phase und Zielversion pruefen
#   state                     Version, Dienstzustand und DNS-Antwort ausgeben
#   cleanup                   Container entfernen
#
# Umgebung: NT_PVE (Host), NT_BUILD/NT_NODE (CTIDs), NT_TEMPLATE, NT_BRIDGE,
#           NT_IMAGE (Image-Tag als Quelle des Binaries), NT_PASS,
#           NT_BINARY (ein selbst gebautes Linux-Binary statt des Images; damit
#           laesst sich ein Stand testen, fuer den es noch kein Image gibt).
set -euo pipefail

PVE="${NT_PVE:-192.168.20.9}"
BUILD_ID="${NT_BUILD:-150}"
NODE_ID="${NT_NODE:-151}"
TEMPLATE="${NT_TEMPLATE:-local:vztmpl/debian-13-standard_13.6-1_amd64.tar.zst}"
BRIDGE="${NT_BRIDGE:-vmbr0}"
STORAGE="${NT_STORAGE:-local-lvm}"
IMAGE_TAG="${NT_IMAGE:-}"
LOCAL_BINARY="${NT_BINARY:-}"
PASS="${NT_PASS:-native-update-test-pass-1}"
USER_NAME="${NT_USER:-admin}"
PORT="${NT_PORT:-8000}"

die() { echo "FAIL: $*" >&2; exit 1; }
say() { echo "== $*"; }

pve() { ssh -o BatchMode=yes -o ConnectTimeout=10 "root@$PVE" "$@"; }

# Kommandos reisen base64-kodiert in den Container. Die Kette aus ssh, pct exec
# und zwei Shells zerlegt sonst jedes Anfuehrungszeichen, und solche Fehler sehen
# aus wie Produktfehler: eine Datei liegt angeblich nicht da, die es sehr wohl gibt.
inct() {
  local id="$1" b64
  b64="$(printf '%s' "$2" | base64 -w0)"
  pve "pct exec $id -- sh -c 'printf %s $b64 | base64 -d | bash'"
}
inb() { inct "$BUILD_ID" "$1"; }
inn() { inct "$NODE_ID" "$1"; }

build_ip() { pve "pct exec $BUILD_ID -- ip -4 -o addr show eth0" | awk '{print $4}' | cut -d/ -f1; }

# Das Binary stammt aus dem veroeffentlichten Image, genau wie beim echten
# Release-Artefakt; so testet der Lauf dasselbe Programm, das Nutzer bekommen.
latest_tag() {
  inb "skopeo list-tags docker://ghcr.io/bonderaustriaat/justdns 2>/dev/null \
       | jq -r '.Tags[]' | grep -E '^v[0-9]+\\.[0-9]+\\.[0-9]+(-rc[0-9]+)?\$' \
       | sort -V | tail -1"
}

api() {
  # api <method> <path> [json]; Antwort landet im Ziel unter /tmp/body.json
  local method="$1" path="$2" body="${3:-}" extra=""
  if [ -n "$body" ]; then
    inn "cat > /tmp/req-body.json <<'JSONEOF'
$body
JSONEOF"
    extra="--data @/tmp/req-body.json"
  fi
  local code
  code=$(inn "curl -sS -o /tmp/body.json -w '%{http_code}' -X $method \
    -b /tmp/jar -c /tmp/jar -H 'content-type: application/json' $extra \
    http://127.0.0.1:8080$path")
  case "$code" in
    2*) return 0 ;;
    *) echo "$method $path -> HTTP $code" >&2; inn "cat /tmp/body.json" >&2 || true; return 1 ;;
  esac
}

jq_true() {
  inn "jq -e '$1' /tmp/body.json >/dev/null"
}

cmd_prepare() {
  say "Container anlegen"
  for id in "$BUILD_ID" "$NODE_ID"; do
    pve "pct status $id >/dev/null 2>&1" && die "CT$id existiert bereits, erst cleanup"
  done
  pve "pct create $BUILD_ID $TEMPLATE --hostname justdns-build --cores 2 --memory 2048 \
       --swap 512 --rootfs $STORAGE:10 --net0 name=eth0,bridge=$BRIDGE,ip=dhcp \
       --onboot 0 --unprivileged 1 --description 'Wegwerf: native-update-test' >/dev/null"
  pve "pct create $NODE_ID $TEMPLATE --hostname justdns-native --cores 1 --memory 1024 \
       --swap 512 --rootfs $STORAGE:8 --net0 name=eth0,bridge=$BRIDGE,ip=dhcp \
       --onboot 0 --unprivileged 1 --description 'Wegwerf: native-update-test' >/dev/null"
  pve "pct start $BUILD_ID; pct start $NODE_ID"
  sleep 10
  inb "apt-get update -qq && apt-get install -y -qq skopeo jq python3 curl >/dev/null 2>&1"
  inn "apt-get update -qq && apt-get install -y -qq curl dnsutils jq >/dev/null 2>&1"
  inb "mkdir -p /root/native /srv"
  if [ -n "$LOCAL_BINARY" ]; then
    [ -f "$LOCAL_BINARY" ] || die "NT_BINARY zeigt auf nichts: $LOCAL_BINARY"
    say "Eigenes Binary uebertragen"
    scp -q -o BatchMode=yes "$LOCAL_BINARY" "root@$PVE:/tmp/own-justdns"
    pve "pct push $BUILD_ID /tmp/own-justdns /root/own-justdns; rm -f /tmp/own-justdns"
    inb "chmod +x /root/own-justdns"
  fi
  say "Installationsdateien uebertragen"
  local src; src="$(cd "$(dirname "$0")/../deploy/native" && pwd)"
  for f in install.sh uninstall.sh updater.sh justdns.service justdns-updater.service env.example; do
    [ -f "$src/$f" ] || die "$src/$f fehlt"
    scp -q -o BatchMode=yes "$src/$f" "root@$PVE:/tmp/nt-$f"
    pve "pct push $BUILD_ID /tmp/nt-$f /root/native/$f; rm -f /tmp/nt-$f"
  done
}

# Legt /srv/<ver>/ mit Tarball und der veroeffentlichten Summenliste an, so wie
# das Release es ausliefert. "broken" ersetzt das Binary durch eines, das sofort
# endet: damit wird der Rollback geprueft.
cmd_build() {
  local image="$1" ver="$2" broken="${3:-}"
  say "Tarball $ver bauen${broken:+ (kaputt)}"
  inb "set -eu
    W=/root/work
    if [ ! -d \$W/rootfs/usr/local/bin ]; then
      rm -rf \$W; mkdir -p \$W/oci \$W/rootfs
      skopeo copy --override-arch amd64 --override-os linux \
        docker://ghcr.io/bonderaustriaat/justdns:$image oci:\$W/oci:x >/dev/null
      m=\$(jq -r '.manifests[0].digest' \$W/oci/index.json | cut -d: -f2)
      for l in \$(jq -r '.layers[].digest' \$W/oci/blobs/sha256/\$m | cut -d: -f2); do
        tar -xzf \$W/oci/blobs/sha256/\$l -C \$W/rootfs 2>/dev/null || true
      done
    fi
    s=\$W/justdns-$ver-linux-amd64
    rm -rf \$s; mkdir -p \$s/lib \$s/geoip
    if [ -f /root/own-justdns ]; then
      cp /root/own-justdns \$s/justdns
    else
      cp \$W/rootfs/usr/local/bin/justdns \$s/justdns
    fi
    cp -a \$W/rootfs/usr/share/justdns/geoip/. \$s/geoip/ 2>/dev/null || true
    echo $ver > \$s/version
    cp -a \$W/rootfs/usr/local/lib/. \$s/lib/ 2>/dev/null || true
    rmdir \$s/lib 2>/dev/null || true
    cp /root/native/* \$s/
    chmod +x \$s/install.sh \$s/uninstall.sh \$s/updater.sh \$s/justdns
    if [ '$broken' = broken ]; then printf '#!/bin/sh\nexit 7\n' > \$s/justdns; chmod +x \$s/justdns; fi
    cd \$s && find . -type f ! -name SHA256SUMS -printf '%P\n' | sort | xargs sha256sum > SHA256SUMS
    mkdir -p /srv/$ver
    tar -czf /srv/$ver/justdns-$ver-linux-amd64.tar.gz -C \$W justdns-$ver-linux-amd64
    cd /srv/$ver && sha256sum ./*.tar.gz > SHA256SUMS"
}

cmd_serve() {
  say "Release-Ablage starten"
  # Als Dienst, nicht als Hintergrundprozess: pct exec nimmt seine Kinder beim
  # Beenden mit, und dann steht die Ablage nicht mehr.
  inb "systemctl is-active --quiet justdns-srv || systemd-run --unit=justdns-srv --working-directory=/srv python3 -m http.server $PORT >/dev/null"
  sleep 2
  inb "curl -fsS -o /dev/null http://127.0.0.1:$PORT/ && echo erreichbar"
}

cmd_install() {
  local ver="$1" ip
  ip="$(build_ip)"
  say "$ver installieren, Ablage http://$ip:$PORT"
  pve "pct pull $BUILD_ID /srv/$ver/justdns-$ver-linux-amd64.tar.gz /tmp/nt.tar.gz
       pct push $NODE_ID /tmp/nt.tar.gz /root/nt.tar.gz
       rm -f /tmp/nt.tar.gz"
  inn "set -eu
    cd /root && rm -rf justdns-$ver-linux-amd64 && tar -xzf nt.tar.gz
    cd justdns-$ver-linux-amd64 && ./install.sh >/tmp/install.log 2>&1 || { tail -5 /tmp/install.log; exit 1; }
    grep -q JUSTDNS_UPDATE_BASE_URL /etc/justdns/env || {
      echo JUSTDNS_UPDATE_BASE_URL=http://$ip:$PORT >> /etc/justdns/env
      echo JUSTDNS_UPDATE_INSECURE=1 >> /etc/justdns/env
      systemctl restart justdns justdns-updater
    }"
  local i=0
  while [ "$i" -lt 30 ]; do
    inn "curl -fsS -o /dev/null http://127.0.0.1:8080/api/health" >/dev/null 2>&1 && { say "erreichbar"; return 0; }
    i=$((i + 1)); sleep 2
  done
  die "Web-Oberflaeche antwortet nicht"
}

cmd_seed() {
  say "Daten anlegen"
  # Erstanmeldung darf fehlschlagen: bei einem zweiten Lauf gibt es den Admin schon.
  api POST /api/auth/setup "{\"username\":\"$USER_NAME\",\"password\":\"$PASS\"}" || true
  api POST /api/auth/login "{\"username\":\"$USER_NAME\",\"password\":\"$PASS\"}" || die "Anmeldung fehlgeschlagen"
  api POST /api/rewrites '{"names":["native-test.home"],"ips":["192.168.77.7"]}' || die "Rewrite nicht angelegt"
  api POST /api/clients '{"target":"192.168.77.8","name":"native-test-device"}' || die "Geraet nicht angelegt"
  inn "sha256sum /var/lib/justdns-keys/master.key | cut -d' ' -f1 > /tmp/keysum
    test -s /tmp/keysum"
  say "angelegt"
}

cmd_verify() {
  say "Daten pruefen"
  api POST /api/auth/login "{\"username\":\"$USER_NAME\",\"password\":\"$PASS\"}" || die "Anmeldung nach dem Update fehlgeschlagen"
  api GET /api/rewrites || die "Rewrites nicht lesbar"
  jq_true '[.rewrites[]?|select(.name=="native-test.home" and (.ips|index("192.168.77.7")))]|length==1' \
    || die "Rewrite ist nach dem Update weg"
  api GET /api/clients || die "Geraete nicht lesbar"
  jq_true '[.clients[]?|select(.name=="native-test-device" and .target=="192.168.77.8")]|length==1' \
    || die "Geraet ist nach dem Update weg"
  # Ohne die Leerpruefung wuerden zwei fehlende Dateien als gleich gelten.
  inn "test -s /tmp/keysum
    now=\$(sha256sum /var/lib/justdns-keys/master.key | cut -d' ' -f1)
    test -n \"\$now\"
    test \"\$now\" = \"\$(cat /tmp/keysum)\"" \
    || die "Der Schluessel fehlt oder wurde ersetzt"
  say "Daten und Schluessel unveraendert"
}

cmd_update() {
  local ver="$1"
  say "Update auf $ver anfordern"
  inn "rm -f /var/lib/justdns/update/status.json
    printf '%s' '{\"version\":\"$ver\",\"requestedBy\":\"test\",\"requestedAtMs\":1}' > /tmp/req.json
    install -o justdns -g justdns -m 0644 /tmp/req.json /var/lib/justdns/update/request.json"
  local i=0 s=""
  while [ "$i" -lt 40 ]; do
    sleep 5
    s="$(inn "cat /var/lib/justdns/update/status.json 2>/dev/null || true")"
    case "$s" in
      *'"done"'*|*'"failed"'*|*'"rolled_back"'*) echo "$s"; return 0 ;;
    esac
    i=$((i + 1))
  done
  die "keine Endphase nach 200 s (zuletzt: ${s:-nichts})"
}

cmd_expect() {
  local phase="$1" ver="$2" s
  s="$(inn "cat /var/lib/justdns/update/status.json")"
  case "$s" in
    *"\"phase\":\"$phase\""*) ;;
    *) die "Phase ist nicht $phase: $s" ;;
  esac
  case "$s" in
    *"\"targetVersion\":\"$ver\""*) ;;
    *) die "Zielversion ist nicht $ver: $s" ;;
  esac
  say "Phase $phase fuer $ver"
}

cmd_state() {
  inn "echo \"Version: \$(cat /usr/share/justdns/version)\"
    systemctl show justdns -p ActiveState -p SubState -p NRestarts | tr '\n' ' '; echo
    dig +short +timeout=3 example.com @127.0.0.1 | head -1"
}

assert_version() {
  local want="$1" have
  have="$(inn "cat /usr/share/justdns/version")"
  [ "$have" = "$want" ] || die "Version ist $have, erwartet $want"
}

assert_healthy() {
  local sub
  sub="$(inn "systemctl show justdns -p SubState --value")"
  [ "$sub" = running ] || die "Dienst ist nicht running, sondern $sub"
  inn "dig +short +timeout=3 example.com @127.0.0.1 | head -1 | grep -q ." \
    || die "DNS antwortet nicht"
}

cmd_cleanup() {
  say "Container entfernen"
  for id in "$BUILD_ID" "$NODE_ID"; do
    pve "pct stop $id >/dev/null 2>&1; pct destroy $id >/dev/null 2>&1" || true
  done
}

cmd_all() {
  local base="${IMAGE_TAG:-}"
  cmd_prepare
  [ -n "$base" ] || base="$(latest_tag)"
  [ -n "$base" ] || die "kein Image-Tag gefunden"
  say "Binary aus Image $base"
  # Drei Staende: ein rc als Ausgangspunkt, das Stable darueber (dieser Weg war
  # schon einmal blockiert) und ein kaputtes Release fuer den Rollback.
  cmd_build "$base" v9.0.0-rc1
  cmd_build "$base" v9.0.0
  cmd_build "$base" v9.1.0 broken
  cmd_serve
  cmd_install v9.0.0-rc1
  cmd_seed

  say "1. rc auf Stable"
  cmd_update v9.0.0 >/dev/null
  cmd_expect done v9.0.0
  assert_version v9.0.0
  assert_healthy
  cmd_verify

  say "2. Rueckschritt wird abgelehnt"
  cmd_update v9.0.0-rc1 >/dev/null
  cmd_expect failed v9.0.0-rc1
  assert_version v9.0.0
  assert_healthy

  say "3. kaputtes Release wird zurueckgerollt"
  cmd_update v9.1.0 >/dev/null
  cmd_expect rolled_back v9.1.0
  assert_version v9.0.0
  assert_healthy
  cmd_verify

  say "4. gefaelschtes Archiv wird abgelehnt"
  inb "mkdir -p /srv/v9.2.0 && cp /srv/v9.1.0/justdns-v9.1.0-linux-amd64.tar.gz /srv/v9.2.0/justdns-v9.2.0-linux-amd64.tar.gz
    printf '%s  ./justdns-v9.2.0-linux-amd64.tar.gz\n' 0000000000000000000000000000000000000000000000000000000000000000 > /srv/v9.2.0/SHA256SUMS"
  cmd_update v9.2.0 >/dev/null
  cmd_expect failed v9.2.0
  assert_version v9.0.0
  assert_healthy

  say "5. Dienst laesst sich zuegig stoppen"
  local secs
  secs="$(inn "t0=\$(date +%s); timeout 30 systemctl stop justdns-updater >/dev/null 2>&1; echo \$((\$(date +%s)-t0))")"
  [ "$secs" -le 10 ] || die "Stoppen dauerte ${secs}s"
  inn "systemctl start justdns-updater"

  say "6. Deinstallation laesst Daten stehen"
  inn "cd /root/justdns-v9.0.0-linux-amd64 2>/dev/null || cd /root/justdns-v9.0.0-rc1-linux-amd64
    ./uninstall.sh >/dev/null
    [ ! -f /usr/local/bin/justdns ] || exit 1
    [ -f /var/lib/justdns-keys/master.key ] || exit 1
    [ -f /etc/justdns/env ] || exit 1" || die "Deinstallation hat zu viel oder zu wenig entfernt"

  say "ALLES GRUEN"
  cmd_cleanup
}

case "${1:-all}" in
  all) cmd_all ;;
  prepare) cmd_prepare ;;
  build) shift; cmd_build "$@" ;;
  serve) cmd_serve ;;
  install) shift; cmd_install "$@" ;;
  seed) cmd_seed ;;
  verify) cmd_verify ;;
  update) shift; cmd_update "$@" ;;
  expect) shift; cmd_expect "$@" ;;
  state) cmd_state ;;
  cleanup) cmd_cleanup ;;
  *) die "unbekannter Befehl: $1" ;;
esac
