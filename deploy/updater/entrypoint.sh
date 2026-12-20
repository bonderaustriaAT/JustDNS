#!/bin/sh
# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The updater sidecar loop. Every few seconds it writes a heartbeat (so the UI
# knows a one-click update is possible) and, if the dashboard has written a
# request, performs it and reports progress, all through small JSON files on the
# shared data volume. Only a version string ever crosses from the app; the image
# repository is fixed in the environment, so the app cannot steer this at an
# arbitrary image.
#
# Update = Klon ueber die Docker API, unabhaengig von Compose:
#   Container lesen, Image-Vorgaben herausrechnen, mit neuem Image neu anlegen,
#   alten stoppen und umbenennen, neuen starten, Gesundheit abwarten.
#   Fehlschlag: neuen loeschen, alten zurueck. macvlan/ipvlan: IP und MAC fest.
# Laeuft mit compose (beliebiger Projektname), docker run, Portainer, Unraid, Synology.
set -eu

DATA_DIR="${JUSTDNS_DATA_DIR:-/data}"
UPDATE_DIR="$DATA_DIR/update"
IMAGE="${JUSTDNS_IMAGE:?set JUSTDNS_IMAGE}"
SERVICE="${JUSTDNS_SERVICE:-justdns}"
COMPOSE_FILE="${JUSTDNS_COMPOSE_FILE:-/project/docker-compose.yml}"
# Fehlt die Datei unter diesem Namen, die anderen vier ueblichen im selben
# Ordner nehmen (Reihenfolge wie bei `docker compose`). Ohne das gilt ein Stack
# mit `compose.yaml` als Install ohne Compose: kein Tag in der .env, keine Ports.
if [ ! -f "$COMPOSE_FILE" ]; then
  for _cf in compose.yaml compose.yml docker-compose.yaml docker-compose.yml; do
    if [ -f "$(dirname "$COMPOSE_FILE")/$_cf" ]; then
      COMPOSE_FILE="$(dirname "$COMPOSE_FILE")/$_cf"
      break
    fi
  done
fi
ENV_FILE="${JUSTDNS_ENV_FILE:-/project/.env}"
INTERVAL="${JUSTDNS_UPDATE_POLL:-10}"
# Seconds to wait for the new container to report healthy before rolling back.
HEALTH_TIMEOUT="${JUSTDNS_UPDATE_HEALTH_TIMEOUT:-180}"
# Upstream-Vergleich alt/neu nach "healthy" (Sekunden).
UPSTREAM_TIMEOUT="${JUSTDNS_UPDATE_UPSTREAM_TIMEOUT:-90}"
# Upper bound for one image pull.
PULL_TIMEOUT="${JUSTDNS_UPDATE_PULL_TIMEOUT:-600}"
# An override file we may drop next to the compose file to publish the block
# page's web ports (80/443), so a later `docker compose up` keeps them.
OVERRIDE_FILE="$(dirname "$COMPOSE_FILE")/docker-compose.override.yml"
SPEC_JQ="${JUSTDNS_UPDATER_SPEC:-/usr/local/lib/justdns-updater/clone-spec.jq}"
PRUNE_AWK="${JUSTDNS_UPDATER_PRUNE:-/usr/local/lib/justdns-updater/prune.awk}"
# Swap-Zustand fuer die Wiederaufnahme nach Neustart des Sidecars/Hosts. Im
# Dateisystem des Sidecars, nicht auf dem Datenvolume: die App darf dort
# schreiben und soll dem Sidecar keine Container-IDs unterschieben koennen.
STATE_DIR="${JUSTDNS_UPDATER_STATE_DIR:-/var/lib/justdns-updater}"
STATE_FILE="$STATE_DIR/clone-state.json"
PIN_FILE="$STATE_DIR/clone-pin.json"
# Mindestplatz auf dem Datenvolume (KiB).
DISK_MIN_KB="${JUSTDNS_UPDATE_DISK_MIN_KB:-307200}"
DISK_WARN_KB=1048576
# Namenszusaetze waehrend des Tauschs.
OLD_SUFFIX="-update-old"
NEW_SUFFIX="-update-new"
# Image-Label: neuer Sidecar kann den alten abloesen.
TAKEOVER_LABEL="at.justdns.updater.takeover"
# Abstand, in dem der Updater im Leerlauf zur JustDNS-Version aufschliesst (s).
SYNC_SECS="${JUSTDNS_UPDATER_SYNC_SECS:-600}"
case "$SYNC_SECS" in ''|*[!0-9]*) SYNC_SECS=600 ;; esac
[ "$SYNC_SECS" -ge 10 ] || SYNC_SECS=10

WORK="$(mktemp -d /tmp/justdns-updater.XXXXXX)"
mkdir -p "$UPDATE_DIR" "$STATE_DIR"
# /data ist auch fuer die App beschreibbar: kein Symlink als Update-Ordner.
if [ -L "$UPDATE_DIR" ]; then
  echo "justdns-updater: $UPDATE_DIR is a symlink, refusing to run" >&2
  exit 1
fi

# stdin nach /data/update/<datei>: Temp per mktemp (exklusiv, folgt keinem
# Symlink), dann rename (ersetzt einen Symlink, statt ihm zu folgen).
put_file() {
  _t=$(mktemp "$UPDATE_DIR/.tmp.XXXXXX") || return 1
  if cat > "$_t" && mv -f "$_t" "$1"; then
    return 0
  fi
  rm -f "$_t"
  return 1
}

# Mirror all output with a UTC time stamp into the log. Geschrieben im eigenen
# Container, publish_log kopiert es nach $UPDATE_DIR/updater.log fuer das
# Support-Bundle. At LOG_MAX_BYTES the file moves to .1 (one old copy kept), so
# it never grows past twice that.
LOG_FILE="$STATE_DIR/updater.log"
LOG_MAX_BYTES="${JUSTDNS_UPDATE_LOG_MAX:-1048576}"
LOG_ON=0
start_log() {
  fifo="$(mktemp -u /tmp/justdns-updater-log.XXXXXX)" || return 0
  mkfifo "$fifo" 2>/dev/null || return 0
  (
    # Never exit early: a dead reader would block the updater.
    set +e
    while IFS= read -r line || [ -n "$line" ]; do
      stamp=$(date -u +%Y-%m-%dT%H:%M:%SZ)
      printf '%s %s\n' "$stamp" "$line"
      printf '%s %s\n' "$stamp" "$line" 2>/dev/null >> "$LOG_FILE"
      size=$(wc -c 2>/dev/null < "$LOG_FILE" || echo 0)
      if [ "${size:-0}" -gt "$LOG_MAX_BYTES" ]; then
        mv -f "$LOG_FILE" "$LOG_FILE.1" 2>/dev/null
      fi
    done < "$fifo"
  ) &
  log_pid=$!
  exec > "$fifo" 2>&1
  rm -f "$fifo"
  LOG_ON=1
}
log_pid=""
BEAT_PID=""
# On exit: Herzschlag stoppen, close the pipe, let the reader write the last lines.
on_exit() {
  [ -n "$BEAT_PID" ] && kill "$BEAT_PID" 2>/dev/null
  if [ -n "$log_pid" ]; then
    exec >&- 2>&-
    wait "$log_pid" 2>/dev/null
  fi
  rm -rf "$WORK"
}
trap on_exit EXIT
# Neuer Sidecar (Selbstupdate, Neuanlage): bisheriges Log aus /data/update
# uebernehmen. Nur echte Dateien, kein Symlink, begrenzt.
for _f in updater.log updater.log.1; do
  if [ ! -e "$STATE_DIR/$_f" ] && [ -f "$UPDATE_DIR/$_f" ] && [ ! -L "$UPDATE_DIR/$_f" ]; then
    head -c "${JUSTDNS_UPDATE_LOG_MAX:-1048576}" "$UPDATE_DIR/$_f" > "$STATE_DIR/$_f" 2>/dev/null || true
  fi
done
start_log

now_ms() { echo "$(( $(date +%s) * 1000 ))"; }

# Log nach /data/update spiegeln, nur wenn es sich geaendert hat.
LOG_PUBLISHED=""
publish_log() {
  [ "$LOG_ON" = 1 ] || return 0
  _a=0
  _b=0
  [ -f "$LOG_FILE" ] && _a=$(wc -c < "$LOG_FILE")
  [ -f "$LOG_FILE.1" ] && _b=$(wc -c < "$LOG_FILE.1")
  _sig="$_a:$_b"
  [ "$_sig" = "$LOG_PUBLISHED" ] && return 0
  [ -f "$LOG_FILE" ] && { put_file "$UPDATE_DIR/updater.log" < "$LOG_FILE" || true; }
  [ -f "$LOG_FILE.1" ] && { put_file "$UPDATE_DIR/updater.log.1" < "$LOG_FILE.1" || true; }
  LOG_PUBLISHED="$_sig"
}

# Write status.json atomically: phase, message, target version, optional IP
# change (previous, current) on macvlan/ipvlan.
write_status() {
  jq -nc \
    --arg phase "$1" --arg message "$2" --arg target "$3" \
    --arg before "${4:-}" --arg after "${5:-}" --argjson at "$(now_ms)" \
    '{phase: $phase, message: $message, targetVersion: $target, updatedAtMs: $at}
     + (if $before != "" or $after != "" then {ipBefore: $before, ipAfter: $after} else {} end)' |
    put_file "$UPDATE_DIR/status.json"
  echo "phase $1 ($3): $2"
  publish_log || true
}

# Accept a plain release version or a pre-release (vX.Y.Z-rcN) for the beta
# channel, so nothing odd reaches docker.
valid_version() {
  case "$1" in *[!a-z0-9.-]*) return 1 ;; esac
  printf '%s' "$1" | grep -Eqx 'v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?'
}

# Sortierschluessel einer Version; Release ohne -rc steht ueber seinen rcs.
ver_key() {
  echo "$1" | sed -E 's/^v//; s/-rc/ /' | awk '{
    split($1, p, "."); rc = ($2 == "") ? 99999 : $2;
    printf "k%05d%05d%05d%05d\n", p[1], p[2], p[3], rc }'
}

# 0, wenn $1 aelter als $2 ist (beide gueltig). Schluessel als Text vergleichen.
ver_lt() {
  valid_version "$1" && valid_version "$2" || return 1
  awk -v a="$(ver_key "$1")" -v b="$(ver_key "$2")" 'BEGIN { exit !(a < b) }'
}

# --- Herzschlag ------------------------------------------------------------------

# Features this updater understands, advertised in every heartbeat so the app can
# tell an older sidecar apart from a current one. `rc`: accepts -rcN versions.
# `netports`: no port override on macvlan/ipvlan/host, retry without it. `log`:
# updater.log. `clone`: Update per Klon ueber die Docker API. `check`:
# Vorabpruefung ueber check-request.json. `selfupdate`: hebt sich selbst mit an.
# `portfix`: belegter Port kostet nur sich selbst, Nachtrag auch im Leerlauf.
FEATURES='["rc","netports","clone","check","selfupdate","selffirst","portfix"'
[ "$LOG_ON" = 1 ] && FEATURES="$FEATURES"',"log"'
FEATURES="$FEATURES]"

# Heartbeat atomar (put_file): die App liest daraus die Features und darf nie
# eine halbe Datei sehen.
beat() {
  printf '{"ts":%s,"features":%s}\n' "$(now_ms)" "$FEATURES" | put_file "$UPDATE_DIR/updater.json"
}

# Eigener Prozess, damit der Herzschlag auch waehrend Pull, Gesundheitswarten
# und Selbstupdate weiterlaeuft. Nur solange $WORK/beat-on existiert.
(
  set +e
  while [ -d "$WORK" ]; do
    [ -f "$WORK/beat-on" ] && beat
    publish_log
    sleep "$INTERVAL"
  done
) >/dev/null 2>&1 &
BEAT_PID=$!

# --- Docker API -------------------------------------------------------------

# DOCKER_HOST=tcp://… (Socket-Proxy) oder der Unix-Socket.
case "${DOCKER_HOST:-}" in
  tcp://*) API_URL="http://${DOCKER_HOST#tcp://}"; SOCK_ARGS="" ;;
  unix://*) API_URL="http://docker"; SOCK_ARGS="--unix-socket ${DOCKER_HOST#unix://}" ;;
  *) API_URL="http://docker"; SOCK_ARGS="--unix-socket /var/run/docker.sock" ;;
esac
API_V=""
MODERN=false
API_CODE=000
RESP="$WORK/resp.json"

# api METHOD PATH [JSON-DATEI]: Antwort in $RESP, Code in $API_CODE, 0 bei 2xx.
api() {
  _m="$1"
  _p="$2"
  _d="${3:-}"
  _url="$API_URL${API_V:+/$API_V}$_p"
  if [ -n "$_d" ]; then
    # shellcheck disable=SC2086
    API_CODE=$(curl -sS $SOCK_ARGS -o "$RESP" -w '%{http_code}' -X "$_m" --max-time 120 \
      -H 'Content-Type: application/json' --data-binary "@$_d" "$_url" 2>/dev/null) || API_CODE=000
  else
    # shellcheck disable=SC2086
    API_CODE=$(curl -sS $SOCK_ARGS -o "$RESP" -w '%{http_code}' -X "$_m" --max-time 120 \
      "$_url" 2>/dev/null) || API_CODE=000
  fi
  case "$API_CODE" in
    2*) return 0 ;;
  esac
  return 1
}

# Fehlermeldung der letzten Antwort.
api_err() {
  msg=$(jq -r '.message // empty' "$RESP" 2>/dev/null || true)
  [ -n "$msg" ] || msg="http $API_CODE"
  printf '%s' "$msg" | tr -d '\r' | head -c 300
}

enc() { printf '%s' "$1" | jq -sRr @uri; }

# a >= b fuer API-Versionen "1.44".
api_ge() {
  am=${1%%.*}; an=${1#*.}; bm=${2%%.*}; bn=${2#*.}
  [ "$am" -gt "$bm" ] 2>/dev/null && return 0
  [ "$am" -eq "$bm" ] 2>/dev/null && [ "$an" -ge "$bn" ] 2>/dev/null
}

# API-Version aushandeln: ab 1.44 fest v1.44, sonst die des Servers (min. 1.40).
SERVER_API=""
api_setup() {
  API_V=""
  api GET /version || return 1
  SERVER_API=$(jq -r '.ApiVersion // empty' "$RESP")
  [ -n "$SERVER_API" ] || return 1
  if api_ge "$SERVER_API" 1.44; then
    API_V="v1.44"
    MODERN=true
  elif api_ge "$SERVER_API" 1.40; then
    API_V="v$SERVER_API"
    MODERN=false
  else
    return 1
  fi
}

# Host daemon reachable with an API we speak (>= 1.40, Docker 19.03).
daemon_ok() { api_setup; }

# Containerliste als JSON-Array (alle, auch gestoppte).
list_containers() {
  api GET "/containers/json?all=1" || return 1
  cp "$RESP" "$WORK/list.json"
}

# Eindeutige ID aus einer gefilterten Liste (Tausch-Reste ausgenommen).
pick_one() {
  jq -r --arg o "$OLD_SUFFIX" --arg n "$NEW_SUFFIX" '
    [.[] | select(((.Names // [])[0] // "") as $nm | ($nm | endswith($o) or endswith($n)) | not)]
    | if length == 1 then .[0].Id else empty end' "$1"
}

# --- Eigener Container --------------------------------------------------------

SELF_ID=""
SELF_NAME=""
SELF_PROJECT=""
SELF_IMAGE_REF=""
SELF_IMAGE_ID=""
self_info() {
  [ -n "$SELF_ID" ] && return 0
  h=$(hostname 2>/dev/null || true)
  # Hostname kann auf einen fremden Container zeigen: nur annehmen, wenn es ein Updater ist.
  if [ -n "$h" ] && api GET "/containers/$(enc "$h")/json" &&
    jq -e --arg l "$TAKEOVER_LABEL" \
      '((.Config.Image // "") | test("justdns-updater")) or (((.Config.Labels // {})[$l] // "") == "1")' \
      "$RESP" >/dev/null; then
    :
  elif list_containers; then
    sid=$(jq -r '[.[] | select((.Image // "") | test("justdns-updater"))] | if length == 1 then .[0].Id else empty end' "$WORK/list.json")
    [ -n "$sid" ] && api GET "/containers/$sid/json" || return 1
  else
    return 1
  fi
  SELF_ID=$(jq -r '.Id' "$RESP")
  SELF_NAME=$(jq -r '.Name | ltrimstr("/")' "$RESP")
  SELF_PROJECT=$(jq -r '.Config.Labels["com.docker.compose.project"] // empty' "$RESP")
  SELF_IMAGE_REF=$(jq -r '.Config.Image' "$RESP")
  SELF_IMAGE_ID=$(jq -r '.Image' "$RESP")
}

# --- Der JustDNS-Container ----------------------------------------------------

# ID des JustDNS-Containers: JUSTDNS_CONTAINER, Compose-Projekt des Sidecars +
# Dienst, Containername, sonst der einzige Container mit unserem Image.
service_id() {
  if [ -n "${JUSTDNS_CONTAINER:-}" ]; then
    api GET "/containers/$(enc "$JUSTDNS_CONTAINER")/json" && jq -r '.Id' "$RESP"
    return 0
  fi
  self_info || true
  if [ -n "$SELF_PROJECT" ]; then
    filt=$(jq -nc --arg p "$SELF_PROJECT" --arg s "$SERVICE" \
      '{label: ["com.docker.compose.project=\($p)", "com.docker.compose.service=\($s)"]}' | jq -sRr @uri)
    if api GET "/containers/json?all=1&filters=$filt"; then
      cp "$RESP" "$WORK/cand.json"
      cid=$(pick_one "$WORK/cand.json")
      if [ -n "$cid" ]; then
        echo "$cid"
        return 0
      fi
    fi
  fi
  if api GET "/containers/$(enc "$SERVICE")/json"; then
    jq -r '.Id' "$RESP"
    return 0
  fi
  if list_containers; then
    jq --arg img "$IMAGE" '[.[] | select((.Image // "") as $i | $i == $img or ($i | startswith($img + ":")) or ($i | startswith($img + "@")))]' \
      "$WORK/list.json" > "$WORK/cand.json"
    pick_one "$WORK/cand.json"
  fi
}

# Netze eines Containers: {"<name>": {driver, v4, v6}}.
net_json() {
  out='{}'
  for net in $(jq -r '.NetworkSettings.Networks // {} | keys[]' "$1"); do
    if api GET "/networks/$(enc "$net")"; then
      info=$(jq -c '{
        driver: .Driver,
        v4: ([.IPAM.Config[]? | (.Subnet // "") | select(. != "" and (contains(":") | not))] | length > 0),
        v6: ([.IPAM.Config[]? | (.Subnet // "") | select(contains(":"))] | length > 0)}' "$RESP")
    else
      info='{"driver":"unknown","v4":false,"v6":false}'
    fi
    out=$(printf '%s' "$out" | jq -c --arg k "$net" --argjson v "$info" '.[$k] = $v')
  done
  printf '%s\n' "$out"
}

# Spec bauen: build_spec <container-id> <image-ref> <ports-json> <ziel>
# Legt <ziel> (Spec) sowie $WORK/old.json und $WORK/nets.json an.
SPEC_ERR=""
build_spec() {
  SPEC_ERR=""
  if ! api GET "/containers/$1/json"; then
    SPEC_ERR="cannot read the container: $(api_err)"
    return 1
  fi
  cp "$RESP" "$WORK/old.json"
  img_id=$(jq -r '.Image' "$WORK/old.json")
  # Image-Namen roh: Docker erwartet die Schraegstriche unkodiert.
  if ! api GET "/images/$img_id/json"; then
    SPEC_ERR="cannot read the image of the running container: $(api_err)"
    return 1
  fi
  cp "$RESP" "$WORK/oldimg.json"
  net_json "$WORK/old.json" > "$WORK/nets.json"
  if ! jq -n \
    --argjson c "$(cat "$WORK/old.json")" \
    --argjson i "$(cat "$WORK/oldimg.json")" \
    --argjson n "$(cat "$WORK/nets.json")" \
    --arg image "$2" \
    --argjson modern "$MODERN" \
    --argjson ports "$3" \
    -f "$SPEC_JQ" > "$4" 2> "$WORK/jq.err"; then
    SPEC_ERR="cannot build the new container definition: $(head -c 200 "$WORK/jq.err")"
    return 1
  fi
}

# "net=ip" der macvlan/ipvlan-Adressen eines Containers, sortiert.
lan_ips() {
  [ -n "$1" ] || return 0
  api GET "/containers/$1/json" || return 0
  cp "$RESP" "$WORK/ipc.json"
  net_json "$WORK/ipc.json" > "$WORK/ipn.json"
  jq -r --argjson n "$(cat "$WORK/ipn.json")" '
    [.NetworkSettings.Networks // {} | to_entries[]
     | select(($n[.key].driver // "") as $d | $d == "macvlan" or $d == "ipvlan")
     | select((.value.IPAddress // "") != "")
     | "\(.key)=\(.value.IPAddress)"] | sort | join(" ")' "$WORK/ipc.json" | tr -cd 'A-Za-z0-9_.:= -'
}

# Container entfernen, Volumes bleiben (anonyme Volumes nutzt der andere weiter).
remove_container() {
  api DELETE "/containers/$1?force=1&v=0" || [ "$API_CODE" = 404 ]
}

# Gestoppten Rest eines frueheren Laufs entfernen; laufende nie.
remove_leftover() {
  if api GET "/containers/$(enc "$1")/json"; then
    if [ "$(jq -r '.State.Running' "$RESP")" = true ]; then
      return 1
    fi
    remove_container "$(jq -r '.Id' "$RESP")"
  fi
  return 0
}

# Poll a container until healthy. No healthcheck: running for 15 s counts.
# Fails on unhealthy, exited/dead or timeout.
wait_healthy() {
  waited=0
  while [ "$waited" -lt "$HEALTH_TIMEOUT" ]; do
    if api GET "/containers/$1/json"; then
      run=$(jq -r '.State.Status' "$RESP")
      health=$(jq -r '.State.Health.Status // "none"' "$RESP")
      case "$run" in
        exited|dead) return 1 ;;
      esac
      case "$health" in
        healthy) return 0 ;;
        unhealthy) return 1 ;;
        none)
          if [ "$run" = running ] && [ "$waited" -ge 15 ]; then
            return 0
          fi
          ;;
      esac
    elif [ "$API_CODE" = 404 ]; then
      return 1
    fi
    sleep 5
    waited=$((waited + 5))
  done
  return 1
}

# Upstream-Werte aus dem Health-Log einer Inspect-Datei, aelteste zuerst.
# JSON ohne Feld "upstream" (aeltere Version) = "none", kein JSON = nichts.
health_upstreams() {
  jq -r '.State.Health.Log // [] | .[] | .Output // ""
    | (try fromjson catch null) | objects | .upstream // "none"
    | select(. == "ok" or . == "fail" or . == "unknown" or . == "none")' "$1" 2>/dev/null || true
}

# Neuen Container beobachten, solange der alte Upstreams erreichte.
# 1 = mind. 3 x "fail" ohne ein "ok", 2 = Container beendet/ungesund.
# Zeitgrenze, unbekannt oder Version ohne Feld = 0 (Update bleibt).
wait_upstream() {
  waited=0
  while [ "$waited" -lt "$UPSTREAM_TIMEOUT" ]; do
    if api GET "/containers/$1/json"; then
      cp "$RESP" "$WORK/upn.json"
      case "$(jq -r '.State.Status' "$WORK/upn.json")" in
        exited|dead) return 2 ;;
      esac
      if [ "$(jq -r '.State.Health.Status // "none"' "$WORK/upn.json")" = unhealthy ]; then
        return 2
      fi
      ups=$(health_upstreams "$WORK/upn.json")
      if printf '%s\n' "$ups" | grep -qxE 'ok|none'; then
        return 0
      fi
      fails=$(printf '%s\n' "$ups" | grep -cx fail || true)
      if [ "${fails:-0}" -ge 3 ]; then
        return 1
      fi
    elif [ "$API_CODE" = 404 ]; then
      return 0
    fi
    sleep 5
    waited=$((waited + 5))
  done
  return 0
}

# Netze mit festgeschriebener IP/MAC am Container neu verbinden (Rollback).
repin() {
  [ -f "$PIN_FILE" ] || return 0
  api GET "/containers/$1/json" || return 0
  cp "$RESP" "$WORK/pinc.json"
  count=$(jq 'length' "$PIN_FILE")
  idx=0
  while [ "$idx" -lt "$count" ]; do
    jq -c ".[$idx]" "$PIN_FILE" > "$WORK/pin1.json"
    net=$(jq -r '.name' "$WORK/pin1.json")
    idx=$((idx + 1))
    # Laeuft und ist schon richtig: nicht anfassen. Gestoppt immer neu pinnen,
    # sonst vergibt Docker beim Start eine neue MAC.
    if jq -e --slurpfile p "$WORK/pin1.json" --arg net "$net" '
        (.NetworkSettings.Networks[$net] // null) as $ep | ($p[0].config // {}) as $w
        | (.State.Running == true) and $ep != null
          and ((($w.IPAMConfig // {}).IPv4Address // "") as $x | $x == "" or $x == ($ep.IPAddress // ""))
          and ((($w.IPAMConfig // {}).IPv6Address // "") as $x | $x == "" or $x == ($ep.GlobalIPv6Address // ""))
          and (($w.MacAddress // "") as $x | $x == "" or $x == ($ep.MacAddress // ""))' \
        "$WORK/pinc.json" >/dev/null 2>&1; then
      continue
    fi
    jq -c --arg id "$1" '{Container: $id, Force: true}' "$WORK/pin1.json" > "$WORK/dis.json"
    jq -c --arg id "$1" '{Container: $id, EndpointConfig: .config}' "$WORK/pin1.json" > "$WORK/con.json"
    api POST "/networks/$(enc "$net")/disconnect" "$WORK/dis.json" || true
    if ! api POST "/networks/$(enc "$net")/connect" "$WORK/con.json"; then
      echo "rollback: could not pin the address on $net: $(api_err)"
      # Nie ohne Netz lassen: ohne feste Adresse wieder verbinden.
      jq -nc --arg id "$1" '{Container: $id}' > "$WORK/con0.json"
      api POST "/networks/$(enc "$net")/connect" "$WORK/con0.json" ||
        echo "rollback: could not reattach $net: $(api_err)"
    fi
  done
}

save_state() {
  # phase old new name version
  jq -nc --arg phase "$1" --arg old "$2" --arg new "$3" --arg name "$4" --arg version "$5" \
    --argjson at "$(now_ms)" '{phase: $phase, old: $old, new: $new, name: $name, version: $version, atMs: $at}' \
    > "$STATE_FILE.tmp"
  mv "$STATE_FILE.tmp" "$STATE_FILE"
}

clear_state() { rm -f "$STATE_FILE" "$PIN_FILE"; }

# Alten Container zurueckholen: neuen weg, Name zurueck, IP/MAC fest, starten.
# 0 = zurueck, 1 = gescheitert (Grund in SWAP_ERR), 4 = alter weg, neuer behalten.
rollback_swap() {
  # old new name
  if ! api GET "/containers/$1/json"; then
    # Alten zuerst pruefen: ist er weg, nie auch noch den neuen loeschen.
    if [ "$API_CODE" = 404 ] && [ -n "$2" ] && api GET "/containers/$2/json"; then
      echo "rollback: previous container is gone, keeping the new one"
      cur=$(jq -r '.Name | ltrimstr("/")' "$RESP")
      if [ "$cur" != "$3" ]; then
        api POST "/containers/$2/rename?name=$(enc "$3")" || echo "rollback: rename failed: $(api_err)"
      fi
      api POST "/containers/$2/start" || [ "$API_CODE" = 304 ] || echo "rollback: start failed: $(api_err)"
      clear_state
      return 4
    fi
    echo "rollback: previous container is gone"
    SWAP_ERR="${SWAP_ERR:+$SWAP_ERR; }the previous container is gone"
    return 1
  fi
  cur=$(jq -r '.Name | ltrimstr("/")' "$RESP")
  if [ -n "$2" ] && ! remove_container "$2"; then
    echo "rollback: could not remove the new container: $(api_err)"
  fi
  if rollback_clone "$1" "$3"; then
    clear_state
    return 0
  fi
  if [ "$cur" != "$3" ] && ! api POST "/containers/$1/rename?name=$(enc "$3")"; then
    echo "rollback: rename failed: $(api_err)"
    # DNS trotzdem wieder hoch, aber als Fehlschlag melden: Name muss von Hand zurueck.
    api POST "/containers/$1/start" || true
    SWAP_ERR="${SWAP_ERR:+$SWAP_ERR; }the previous container runs as $cur and could not get its name $3 back"
    clear_state
    return 1
  fi
  repin "$1"
  if ! api POST "/containers/$1/start" && [ "$API_CODE" != 304 ]; then
    echo "rollback: start failed: $(api_err)"
    SWAP_ERR="${SWAP_ERR:+$SWAP_ERR; }the previous container did not start"
    return 1
  fi
  clear_state
  wait_healthy "$1" || echo "rollback: previous container not healthy yet"
  return 0
}

# Alten Stand als Klon mit fester IP/MAC zurueckholen: rollback_clone <old> <name>.
# Docker (ab 25) gibt einem gestoppten Container beim Start eine neue MAC, ein
# nachtraegliches connect haelt sie nicht fest; ein Create mit MAC je Netz schon.
# 0 = Klon laeuft unter <name>, alter geloescht; 1 = nichts geaendert.
rollback_clone() {
  [ "$MODERN" = true ] || return 1
  [ -f "$PIN_FILE" ] || return 1
  jq -e 'any(.[]; (.config.MacAddress // "") != "")' "$PIN_FILE" >/dev/null 2>&1 || return 1
  api GET "/containers/$1/json" || return 1
  [ "$(jq -r '.State.Running' "$RESP")" = true ] && return 1
  [ "$(jq -r '.Name | ltrimstr("/")' "$RESP")" = "$2" ] && return 1
  img_ref=$(jq -r '.Config.Image // empty' "$RESP")
  img_id=$(jq -r '.Image' "$RESP")
  # Tag zeigt inzwischen woanders hin: Image-ID nehmen.
  if [ -z "$img_ref" ] || ! api GET "/images/$img_ref/json" ||
    [ "$(jq -r '.Id' "$RESP")" != "$img_id" ]; then
    img_ref="$img_id"
  fi
  build_spec "$1" "$img_ref" false "$WORK/rb-spec.json" || return 1
  jq --slurpfile p "$PIN_FILE" '.create | reduce $p[0][] as $x (.;
      if .NetworkingConfig.EndpointsConfig[$x.name] != null
      then .NetworkingConfig.EndpointsConfig[$x.name] += $x.config else . end)' \
    "$WORK/rb-spec.json" > "$WORK/rb-create.json" || return 1
  if ! api POST "/containers/create?name=$(enc "$2")" "$WORK/rb-create.json"; then
    echo "rollback: clone of the previous container failed: $(api_err)"
    return 1
  fi
  rb=$(jq -r '.Id' "$RESP")
  if ! api POST "/containers/$rb/start"; then
    echo "rollback: clone of the previous container did not start: $(api_err)"
    remove_container "$rb" || true
    return 1
  fi
  remove_container "$1" || echo "rollback: could not remove $2$OLD_SUFFIX"
  wait_healthy "$rb" || echo "rollback: previous version not healthy yet"
  return 0
}

# Rollback aus clone_swap: 2 = zurueck, 3 = gescheitert, 4 = neuer behalten.
swap_fail() {
  _r=0
  rollback_swap "$1" "$2" "$3" || _r=$?
  case "$_r" in
    0) return 2 ;;
    4) return 4 ;;
  esac
  return 3
}

# Tausch: clone_swap <old-id> <spec> <version>
# 0 = neuer gesund, 1 = nichts geaendert (Create scheiterte),
# 2 = zurueckgerollt, 3 = Rollback gescheitert, 4 = alter weg, neuer behalten.
# Grund in SWAP_ERR, SWAP_STEP = create|stop|rename|start|health|upstream.
SWAP_ERR=""
SWAP_STEP=""
SWAP_NEW=""
clone_swap() {
  old="$1"
  spec="$2"
  name=$(jq -r '.name' "$spec")
  SWAP_ERR=""
  SWAP_STEP="create"
  SWAP_NEW=""
  if ! remove_leftover "$name$NEW_SUFFIX"; then
    SWAP_ERR="a running container named $name$NEW_SUFFIX is in the way"
    return 1
  fi
  if ! remove_leftover "$name$OLD_SUFFIX"; then
    SWAP_ERR="a running container named $name$OLD_SUFFIX is in the way"
    return 1
  fi
  jq '.create' "$spec" > "$WORK/create.json"
  if ! api POST "/containers/create?name=$(enc "$name$NEW_SUFFIX")" "$WORK/create.json"; then
    SWAP_ERR="could not create the new container: $(api_err)"
    return 1
  fi
  new=$(jq -r '.Id' "$RESP")
  SWAP_NEW="$new"
  # Vor API 1.44: weitere Netze nach dem Create.
  count=$(jq '.connect | length' "$spec")
  idx=0
  while [ "$idx" -lt "$count" ]; do
    net=$(jq -r ".connect[$idx].name" "$spec")
    jq -c --arg id "$new" ".connect[$idx] | {Container: \$id, EndpointConfig: .config}" "$spec" > "$WORK/con.json"
    if ! api POST "/networks/$(enc "$net")/connect" "$WORK/con.json"; then
      SWAP_ERR="could not attach network $net: $(api_err)"
      remove_container "$new"
      return 1
    fi
    idx=$((idx + 1))
  done
  jq '.pin' "$spec" > "$PIN_FILE"
  save_state swapping "$old" "$new" "$name" "$3"

  SWAP_STEP="stop"
  # Eingestellte Stop-Zeit behalten, aber unter dem curl-Limit (120 s).
  stop_t=$(jq -r '.Config.StopTimeout // 20' "$WORK/old.json")
  [ "$stop_t" -ge 0 ] 2>/dev/null || stop_t=20
  [ "$stop_t" -le 100 ] || stop_t=100
  if ! api POST "/containers/$old/stop?t=$stop_t" && [ "$API_CODE" != 304 ]; then
    SWAP_ERR="could not stop the running container: $(api_err)"
    remove_container "$new" || true
    # Stop kann trotz Fehler angekommen sein: alten sicher wieder starten.
    api POST "/containers/$old/start" || [ "$API_CODE" = 304 ] ||
      echo "could not start the running container again: $(api_err)"
    clear_state
    return 1
  fi
  SWAP_STEP="rename"
  if ! api POST "/containers/$old/rename?name=$(enc "$name$OLD_SUFFIX")"; then
    SWAP_ERR="could not rename the running container: $(api_err)"
    swap_fail "$old" "$new" "$name" || return $?
  fi
  if ! api POST "/containers/$new/rename?name=$(enc "$name")"; then
    SWAP_ERR="could not rename the new container: $(api_err)"
    swap_fail "$old" "$new" "$name" || return $?
  fi
  SWAP_STEP="start"
  if ! api POST "/containers/$new/start"; then
    SWAP_ERR="the new container did not start: $(api_err)"
    swap_fail "$old" "$new" "$name" || return $?
  fi
  save_state starting "$old" "$new" "$name" "$3"
  SWAP_STEP="health"
  if ! wait_healthy "$new"; then
    SWAP_ERR="the new container did not become healthy"
    api GET "/containers/$new/logs?stdout=1&stderr=1&tail=20" &&
      tr -cd '[:print:]\n' < "$RESP" | tail -n 20 | sed 's/^/new container: /' || true
    swap_fail "$old" "$new" "$name" || return $?
  fi
  # Alter erreichte Upstreams, neuer nicht: zurueck. Nur wenn beide es melden.
  if [ "$(health_upstreams "$WORK/old.json" | tail -n 1)" = ok ]; then
    SWAP_STEP="upstream"
    up_rc=0
    wait_upstream "$new" || up_rc=$?
    case "$up_rc" in
      1)
        SWAP_ERR="DNS upstreams answer on the previous version but not on the new one"
        swap_fail "$old" "$new" "$name" || return $?
        ;;
      2)
        SWAP_ERR="the new container stopped or turned unhealthy after the health check"
        swap_fail "$old" "$new" "$name" || return $?
        ;;
    esac
  fi
  remove_container "$old" || echo "could not remove the previous container $name$OLD_SUFFIX"
  clear_state
  return 0
}

# Nach Neustart von Sidecar/Host: halben Tausch zu Ende bringen oder zurueckrollen.
recover_swap() {
  [ -f "$STATE_FILE" ] || return 0
  old=$(jq -r '.old // empty' "$STATE_FILE")
  new=$(jq -r '.new // empty' "$STATE_FILE")
  name=$(jq -r '.name // empty' "$STATE_FILE")
  version=$(jq -r '.version // empty' "$STATE_FILE")
  echo "recovering an interrupted update to $version ($name)"
  if [ -n "$new" ] && api GET "/containers/$new/json"; then
    running=$(jq -r '.State.Running' "$RESP")
    cur=$(jq -r '.Name | ltrimstr("/")' "$RESP")
    if [ "$running" = true ] && [ "$cur" = "$name" ] && wait_healthy "$new"; then
      remove_container "$old" || true
      clear_state
      write_status done "updated to $version (finished after the updater restarted)" "$version"
      return 0
    fi
  fi
  rb=1
  if [ -n "$old" ]; then
    rb=0
    rollback_swap "$old" "$new" "$name" || rb=$?
  fi
  case "$rb" in
    0) write_status rolled_back "update to $version was interrupted, rolled back" "$version" ;;
    4) write_status failed "update to $version was interrupted; the previous container is gone, the new one was kept" "$version" ;;
    *)
      clear_state
      write_status failed "update to $version was interrupted and the previous container could not be restored${SWAP_ERR:+ ($SWAP_ERR)}" "$version"
      ;;
  esac
}

# --- .env und Compose-Override (nur wenn Compose-Dateien da sind) --------------

has_compose() { [ -f "$COMPOSE_FILE" ]; }

# Pin JUSTDNS_TAG (oder einen anderen Schluessel) in the env file.
set_env_key() {
  has_compose || return 0
  [ -d "$(dirname "$ENV_FILE")" ] || return 0
  touch "$ENV_FILE" 2>/dev/null || return 0
  if grep -q "^$1=" "$ENV_FILE"; then
    sed -i "s|^$1=.*|$1=$2|" "$ENV_FILE"
  else
    echo "$1=$2" >> "$ENV_FILE"
  fi
}
set_tag() { set_env_key JUSTDNS_TAG "$1"; }

# Current JUSTDNS_TAG in the env file, empty when unset.
get_tag() {
  [ -f "$ENV_FILE" ] || return 0
  sed -n 's/^JUSTDNS_TAG=//p' "$ENV_FILE" | tail -n 1
}

# Put the pre-update tag back; drop the line when there was none.
restore_tag() {
  has_compose || return 0
  if [ -n "$1" ]; then
    set_tag "$1"
  elif [ -f "$ENV_FILE" ]; then
    if [ -n "$prev_tag" ] && [ "$prev_tag" != "$prev_ref" ]; then
      set_tag "$prev_tag"
    else
      sed -i '/^JUSTDNS_TAG=/d' "$ENV_FILE"
    fi
  fi
}

# Ports, die veroeffentlicht werden sollen: 80/443 fuer den Modul-Webserver,
# 9443 fuer das Dashboard ueber HTTPS. Der letzte ist der wichtigste, denn ohne
# ihn ist das Dashboard ueber HTTPS gar nicht erreichbar.
WANT_PORTS="80 443 9443"
DASH_PORT=9443
# Ein Port, den der Host nicht hergibt (belegt), landet hier und wird danach
# nicht mehr angeboten: einer pro Zeile.
PORTS_DECLINED="$UPDATE_DIR/ports-declined"
# Alter Marker: ein belegter Port liess alle drei entfallen, fuer immer. Er wird
# einmalig in die beiden optionalen uebersetzt, damit der Dashboard-Port noch
# eine Chance bekommt; ist er wirklich belegt, traegt ihn der naechste Lauf ein.
NO_PORTS_MARKER="$UPDATE_DIR/no-blockpage-ports"

migrate_ports_marker() {
  [ -f "$NO_PORTS_MARKER" ] || return 0
  if [ ! -f "$PORTS_DECLINED" ]; then
    printf '80\n443\n' | put_file "$PORTS_DECLINED" || return 0
    echo "old no-ports marker: 80/443 stay unpublished, port $DASH_PORT gets another try"
  fi
  rm -f "$NO_PORTS_MARKER"
}

# Diesen Port kuenftig nicht mehr anbieten.
decline_port() {
  { cat "$PORTS_DECLINED" 2>/dev/null || true; printf '%s\n' "$1"; } \
    | grep -E '^[0-9]+$' | sort -u | put_file "$PORTS_DECLINED" || true
  # Override aktualisieren: render_override filtert abgelehnte Ports.
  if override_plain; then
    if ! render_override '' ''; then
      # Keine Ports/Volumes uebrig: Override entfernen.
      [ -z "$(override_section volumes)" ] && rm -f "$OVERRIDE_FILE"
    fi
  fi
}

# Fehlt dem laufenden Container ein gewollter Port, legt das Sidecar ihn im
# Leerlauf gleich neu an, statt auf das naechste Update zu warten. 0 schaltet
# das ab, dann bleibt es beim Eintrag in der Override-Datei.
PORTFIX_AUTO="${JUSTDNS_UPDATER_PORTFIX_AUTO:-1}"
case "$PORTFIX_AUTO" in 1|true|yes|on) PORTFIX_AUTO=1 ;; *) PORTFIX_AUTO=0 ;; esac
# Je Port genau ein Versuch der Automatik: einer pro Zeile. Scheitert er, bleibt
# es beim Override-Eintrag, statt den Dienst immer wieder neu anzulegen.
PORTFIX_TRIED="$UPDATE_DIR/portfix-tried"

# Von den uebergebenen Ports die, die die Automatik noch nicht versucht hat.
portfix_pending() {
  for _pf in $1; do
    grep -qx "$_pf" "$PORTFIX_TRIED" 2>/dev/null || printf '%s
' "$_pf"
  done
  return 0
}

# Diese Ports als versucht merken.
portfix_mark() {
  {
    cat "$PORTFIX_TRIED" 2>/dev/null || true
    for _pm in $1; do printf '%s
' "$_pm"; done
  } | grep -E '^[0-9]+$' | sort -u | put_file "$PORTFIX_TRIED" || true
}

# Nach einem Update darf die Automatik wieder ran: dort kommen die Ports
# ohnehin mit, und ein frueher belegter Port kann inzwischen frei sein.
portfix_reset() {
  rm -f "$PORTFIX_TRIED"
}

# --- Override-Datei -----------------------------------------------------------

# Das benannte Volume fuer den At-rest-Schluessel und sein Ziel im Container.
KEYS_VOLUME="${JUSTDNS_KEYS_VOLUME:-justdns-keys}"
KEYS_DEST="/keys"

# Markerzeile unseres Overrides. Die erste Fassung schrieb nur Ports und hiess
# danach; beide gelten als unsere.
OVERRIDE_MARK="# justdns-updater:"
OVERRIDE_MARK_OLD="# justdns-blockpage-ports:"
# Dienstname aus dem Compose-Label des laufenden Containers, wenn bekannt.
OVERRIDE_SERVICE=""

# Our own override, recognised by its marker line.
own_override() {
  [ -f "$OVERRIDE_FILE" ] || return 1
  head -n 1 "$OVERRIDE_FILE" 2>/dev/null | grep -qE "^($OVERRIDE_MARK|$OVERRIDE_MARK_OLD)"
}

# Unser Override, so wie wir es schreiben: Marker plus ausschliesslich
# Kommentare, services/volumes, ein Dienst, ports/volumes, quotierte
# Listeneintraege und `name:`. Steht noch etwas anderes drin (environment,
# driver_opts, ein zweiter Dienst), hat jemand von Hand ergaenzt und wir fassen
# die Datei nicht an.
override_plain() {
  own_override || return 1
  grep -qvE '^(#.*|services:|volumes:|  [A-Za-z0-9._-]+:|    ports:|    volumes:|    name: [A-Za-z0-9._-]+|      - ".*"|)$' \
    "$OVERRIDE_FILE" 2>/dev/null && return 1
  # Genau ein Dienst unter services:: ein zweiter waere von Hand dazugekommen.
  [ "$(awk '/^services:$/{s=1;next} /^[a-z]+:$/{s=0} s && /^  [A-Za-z0-9._-]+:$/{n++} END{print n+0}' \
      "$OVERRIDE_FILE" 2>/dev/null)" = 1 ] || return 1
  # Unter volumes: nur Deklarationen zu Mounts, die der Dienst auch nutzt; alles
  # andere hat jemand selbst eingetragen.
  for _ov in $(awk '/^volumes:$/{s=1;next} /^[a-z]+:$/{s=0} s && /^  [A-Za-z0-9._-]+:$/{sub(/^  /,""); sub(/:$/,""); print}' "$OVERRIDE_FILE" 2>/dev/null); do
    override_section volumes | grep -Eq "^      - \"$_ov:" || return 1
  done
  return 0
}

# Der Dienstname: der schon im Override steht, sonst der des laufenden
# Containers, sonst der eingestellte.
override_service() {
  _os=''
  [ -f "$OVERRIDE_FILE" ] && _os=$(awk '/^services:$/{s=1;next} /^[a-z]+:$/{s=0} s && /^  [A-Za-z0-9._-]+:$/{sub(/^  /,""); sub(/:$/,""); print; exit}' \
    "$OVERRIDE_FILE" 2>/dev/null)
  [ -n "$_os" ] || _os="$OVERRIDE_SERVICE"
  [ -n "$_os" ] || _os="$SERVICE"
  printf '%s' "$_os"
}

# Die Listeneintraege, die unter `ports:` oder `volumes:` des Dienstes schon in
# unserem Override stehen. $1: ports oder volumes.
override_section() {
  [ -f "$OVERRIDE_FILE" ] || return 0
  awk -v want="    $1:" '
    /^services:$/ { s = 1; next }
    /^[a-z]+:$/   { s = 0; sec = 0; next }
    s && /^    [A-Za-z0-9._-]+:$/ { sec = ($0 == want); next }
    s && sec && /^      - / { print }
  ' "$OVERRIDE_FILE" 2>/dev/null || true
}

# Die /keys-Zeile(n) daraus, mit oder ohne Modus (:ro, :rw).
override_keys() {
  override_section volumes | grep -E "^      - \"[^\"]+:$KEYS_DEST(:[A-Za-z,]+)?\"\$" || true
}

# Quelle einer Mount-Zeile: alles vor dem ersten Doppelpunkt.
mount_source() {
  printf '%s' "$1" | sed 's/^      - "//; s/:.*//'
}

# Benanntes Volume (kein Pfad) und damit top-level zu deklarieren.
named_volume() {
  case "$1" in
    ''|/*|./*|../*|~*|*/*) return 1 ;;
    *) return 0 ;;
  esac
}

# Unser Override neu schreiben: was drinsteht bleibt, das Uebergebene kommt
# dazu. $1 zusaetzliche Port-Zeilen (eine pro Zeile, darf leer sein), $2 die
# Quelle fuer /keys (leer = die bestehende Zeile behalten).
render_override() {
  # Leer schreiben wuerde eine ungueltige Compose-Datei ergeben.
  [ -n "${1:-}" ] || [ -n "${2:-}" ] || [ -n "$(override_section ports)" ] || [ -n "$(override_section volumes)" ] || return 1
  _rp=$(printf '%s\n%s\n' "$(override_section ports)" "${1:-}" | grep -E '^      - ' | awk '!seen[$0]++' || true)
  # Abgelehnte Ports nicht in die Override schreiben.
  if [ -f "$PORTS_DECLINED" ] && [ -n "$_rp" ]; then
    _rp_filter=$(awk '{printf "\"" $0 ":" $0 "/|"}' "$PORTS_DECLINED" 2>/dev/null | sed 's/|$//')
    [ -n "$_rp_filter" ] && _rp=$(printf '%s\n' "$_rp" | grep -vE "$_rp_filter" || true)
  fi
  _rv=$(override_section volumes)
  # Nach dem Filtern: nichts uebrig -> Override waere leer/ungueltig.
  [ -n "$_rp" ] || [ -n "$_rv" ] || [ -n "${1:-}" ] || [ -n "${2:-}" ] || return 1
  if [ -n "${2:-}" ]; then
    case "$2" in
      *'"'*|*'\'*) return 1 ;;
    esac
    _rv=$(printf '%s\n' "$_rv" | grep -E '^      - ' | grep -vE "^      - \"[^\"]+:$KEYS_DEST(:[A-Za-z,]+)?\"\$" || true)
    _rv=$(printf '%s\n      - "%s:%s"\n' "$_rv" "$2" "$KEYS_DEST" | grep -E '^      - ' | awk '!seen[$0]++')
  fi
  _rs=$(override_service)
  # Jedes benannte Volume braucht seine top-level Deklaration, sonst lehnt
  # compose das ganze Projekt ab ("refers to undefined volume").
  _rd=''
  for _rl in $(printf '%s\n' "$_rv" | grep -E '^      - ' | sed 's/^      - "//; s/:.*//' | awk '!seen[$0]++'); do
    named_volume "$_rl" || continue
    _rd="$_rd  $_rl:
    name: $_rl
"
  done
  { printf '%s added automatically by justdns-updater, so an update or a later\n' "$OVERRIDE_MARK"
    printf '# `docker compose up -d` keeps what the running container already has: the\n'
    printf '# module web server (JustHome pages, JustPort reverse proxy) on 80/443, the\n'
    printf '# dashboard over HTTPS on 9443, and the volume with the at-rest key, without\n'
    printf '# which the sealed files (accounts, config) cannot be read. Delete this file\n'
    printf '# and recreate the service if you need none of them.\n'
    printf 'services:\n'
    printf '  %s:\n' "$_rs"
    [ -n "$_rp" ] && printf '    ports:\n%s\n' "$_rp"
    [ -n "$_rv" ] && printf '    volumes:\n%s\n' "$_rv"
    [ -n "$_rd" ] && printf 'volumes:\n%s' "$_rd"
    true
  } > "$OVERRIDE_FILE.tmp" 2>/dev/null || { rm -f "$OVERRIDE_FILE.tmp" 2>/dev/null; return 1; }
  # Platte voll oder Schreibfehler: printf meldet das nicht, die Datei muss
  # also nachgezaehlt werden, bevor sie das intakte Override ersetzt.
  _rw=$(grep -cE '^      - ' "$OVERRIDE_FILE.tmp" 2>/dev/null || echo 0)
  _rn=$(printf '%s\n%s\n' "$_rp" "$_rv" | grep -cE '^      - ' 2>/dev/null || echo 0)
  if ! grep -q "^  $_rs:\$" "$OVERRIDE_FILE.tmp" 2>/dev/null || [ "$_rw" != "$_rn" ]; then
    rm -f "$OVERRIDE_FILE.tmp" 2>/dev/null
    return 1
  fi
  mv -f "$OVERRIDE_FILE.tmp" "$OVERRIDE_FILE" 2>/dev/null || { rm -f "$OVERRIDE_FILE.tmp" 2>/dev/null; return 1; }
}

# Die Ports, die dieser Lauf veroeffentlichen soll, einer pro Zeile: alle
# gewollten ohne die abgelehnten. Nicht bei network_mode host in der Compose-
# Datei; die Netzart des Containers prueft die Spec. Auch ohne Compose-Datei:
# der Klon legt den Container neu an, der Port haelt also auch bei `docker run`.
wanted_ports() {
  if has_compose && grep -Eq 'network_mode:[[:space:]]*"?host' "$COMPOSE_FILE" 2>/dev/null; then
    return 0
  fi
  # Kein `&& continue`: diese Funktion laeuft auch in $(…), wo ein fehlgeschlagenes
  # grep mit `set -e` die Ersetzung abbrechen wuerde.
  for _wp in $WANT_PORTS; do
    if ! grep -qx "$_wp" "$PORTS_DECLINED" 2>/dev/null; then
      printf '%s\n' "$_wp"
    fi
  done
  return 0
}

# Dieselbe Liste als JSON-Array fuer die Spec.
ports_json() {
  wanted_ports | jq -Rsc 'split("\n") | map(select(length > 0))'
}

# Der Port, der den Start blockiert hat: aus der Docker-Meldung
# ("Bind for 0.0.0.0:443 failed"), sonst erst die optionalen, Dashboard-Port
# zuletzt. $1 Meldung, $2 die Ports dieses Versuchs.
busy_port() {
  for _bp in $2; do
    if printf '%s' "$1" | grep -q ":$_bp"; then
      printf '%s' "$_bp"
      return 0
    fi
  done
  for _bp in $WANT_PORTS; do
    for _ap in $2; do
      if [ "$_bp" = "$_ap" ]; then
        printf '%s' "$_bp"
        return 0
      fi
    done
  done
  return 0
}

# Compose-Datei an den Klon angleichen, damit ein spaeteres `docker compose up`
# die Ports behaelt. Nur wenn die Basisdatei den Port nicht schon hat und kein
# fremdes Override existiert. Der Dashboard-Port faehrt mit, sonst ist das
# Dashboard ueber HTTPS nach einem `docker compose up` wieder zu.
# $1: die Ports, die hinein sollen (Leerzeichen getrennt).
write_override() {
  has_compose || return 0
  [ -n "${1:-}" ] || return 0
  # Ein fremdes oder von Hand ergaenztes Override bleibt unveraendert.
  [ -f "$OVERRIDE_FILE" ] && ! override_plain && return 0
  # Fehlt nur, was weder in der Compose-Datei noch schon im Override steht.
  ov_missing=''
  for ov_port in $1; do
    ov_pat='(^|[^0-9])'"$ov_port:$ov_port"'([^0-9]|$)'
    grep -Eq "$ov_pat" "$COMPOSE_FILE" 2>/dev/null && continue
    [ -f "$OVERRIDE_FILE" ] && grep -Eq "$ov_pat" "$OVERRIDE_FILE" 2>/dev/null && continue
    ov_missing="$ov_missing $ov_port"
  done
  [ -z "$ov_missing" ] && return 0
  ov_lines=''
  for ov_port in $ov_missing; do
    ov_lines="$ov_lines      - \"$ov_port:$ov_port/tcp\"
"
  done
  render_override "$ov_lines" '' || return 0
  echo "override: port(s)$ov_missing written to $OVERRIDE_FILE"
}

# --- Schluessel-Volume (/keys) ------------------------------------------------
# Alte Installationen haben in der Compose-Datei kein /keys: das Image legt dort
# ein anonymes Volume an. Ein `docker compose down && up -d` haengt dann ein
# leeres /keys ein, der Schluessel bleibt im alten anonymen Volume liegen und
# JustDNS startet nicht mehr ("master.key missing ... but config.json is sealed").
# Darum einmal den Mount festschreiben. Anonymes Volume heisst dabei: Inhalt in
# das benannte justdns-keys kopieren, ohne Bestehendes zu ueberschreiben; liegt
# dort schon ein anderer Schluessel, wird nichts geschrieben.
KEYS_RC=""
KEYS_ERR=""
# Kopieren im Container: busybox-cp kann kein `cp -a /from/. /to/`, also Datei
# fuer Datei. master.key ueber eine Temp-Datei, damit ein Abbruch keine halbe
# Datei hinterlaesst, und cmp als Beweis, dass die Kopie wirklich die unsere ist.
# 3 = keine master.key in der Quelle, 4 = Ziel hat einen anderen Schluessel,
# 5 = Kopie weicht ab, 6 = Schreibfehler.
KEYS_COPY_CMD='set -u
test -f /from/master.key || exit 3
if [ -f /to/master.key ] && ! cmp -s /from/master.key /to/master.key; then exit 4; fi
if [ ! -f /to/master.key ]; then
  cp -a /from/master.key /to/.master.key.new || exit 6
  mv -f /to/.master.key.new /to/master.key || exit 6
fi
cmp -s /from/master.key /to/master.key || exit 5
for f in /from/.*.sealed /from/*.sealed; do
  [ -f "$f" ] || continue
  b=${f#/from/}
  [ -f "/to/$b" ] || cp -a "$f" "/to/$b" || exit 6
done
exit 0'

# "typ<TAB>quelle" des /keys-Mounts des Containers, leer wenn es keinen gibt.
keys_mount() {
  jq -r --arg d "$KEYS_DEST" '
    [(.Mounts // [])[] | select((.Destination // "") == $d)][0]
    | if . == null then empty
      elif (.Type // "") == "volume" and ((.Name // "") != "") then "volume\t\(.Name)"
      elif (.Type // "") == "bind" and ((.Source // "") != "") then "bind\t\(.Source)"
      else empty end' "$1" 2>/dev/null || true
}

# Der Compose-Dienstname des Containers, falls er von Compose stammt.
compose_service() {
  jq -r '(.Config.Labels // {})["com.docker.compose.service"] // empty' "$1" 2>/dev/null || true
}

# Das Compose-Projekt des Containers.
compose_project() {
  jq -r '(.Config.Labels // {})["com.docker.compose.project"] // empty' "$1" 2>/dev/null || true
}

# Name eines anonymen Volumes: die 64 Hex-Zeichen, die Docker selbst vergibt.
anon_volume() {
  printf '%s' "$1" | grep -qE '^[0-9a-f]{64}$'
}

# Steht /keys schon in der Compose-Datei oder im Override, ist nichts zu tun.
# Kurzform (`- vol:/keys[:mode]`), Langform (`target: /keys`) und volumes_from.
keys_in_files() {
  for _kf in "$COMPOSE_FILE" "$OVERRIDE_FILE"; do
    [ -f "$_kf" ] || continue
    grep -Eq "^[[:space:]]*-[[:space:]]+\"?[^#\"]+:$KEYS_DEST(:[A-Za-z,]+)?\"?[[:space:]]*\$" "$_kf" 2>/dev/null && return 0
    grep -Eq "^[[:space:]]*(-[[:space:]]+)?target:[[:space:]]+\"?$KEYS_DEST\"?[[:space:]]*\$" "$_kf" 2>/dev/null && return 0
    grep -Eq '^[[:space:]]*volumes_from:' "$_kf" 2>/dev/null && return 0
  done
  return 1
}

# Das benannte Volume anlegen, falls es fehlt.
keys_volume_ready() {
  api GET "/volumes/$(enc "$KEYS_VOLUME")" && return 0
  jq -n --arg n "$KEYS_VOLUME" '{Name: $n, Labels: {"at.justdns.volume": "keys"}}' > "$WORK/keyvol.json" 2>/dev/null || return 1
  api POST "/volumes/create" "$WORK/keyvol.json"
}

# $1 -> justdns-keys kopieren, ohne Bestehendes zu ueberschreiben. Laeuft in
# einem kurzlebigen Container aus dem eigenen Image (ist da, braucht kein Netz).
# Rueckgabe 0 kopiert, sonst KEYS_RC (siehe KEYS_COPY_CMD) und KEYS_ERR.
copy_keys() {
  KEYS_RC=""
  KEYS_ERR=""
  self_info || { KEYS_ERR="cannot read my own container"; return 1; }
  _kn="${SELF_NAME:-justdns-updater}-keys-copy"
  if ! remove_leftover "$_kn"; then
    KEYS_ERR="a running container named $_kn is in the way"
    return 1
  fi
  jq -n --arg img "$SELF_IMAGE_REF" --arg from "$1" --arg to "$KEYS_VOLUME" --arg cmd "$KEYS_COPY_CMD" '{
    Image: $img,
    Entrypoint: ["/bin/sh", "-c"],
    Cmd: [$cmd],
    HostConfig: {
      Binds: [($from + ":/from:ro"), ($to + ":/to")],
      NetworkMode: "none",
      AutoRemove: false
    }
  }' > "$WORK/keycopy.json" 2>/dev/null || { KEYS_ERR="cannot build the copy definition"; return 1; }
  if ! api POST "/containers/create?name=$(enc "$_kn")" "$WORK/keycopy.json"; then
    KEYS_ERR=$(api_err)
    return 1
  fi
  _kc=$(jq -r '.Id // empty' "$RESP")
  if [ -z "$_kc" ]; then
    KEYS_ERR="the daemon returned no container id"
    return 1
  fi
  if ! api POST "/containers/$_kc/start"; then
    KEYS_ERR=$(api_err)
    remove_container "$_kc" || true
    return 1
  fi
  # Laeuft der Kopierer in das curl-Limit, bleibt er stehen: nicht abwuergen,
  # sonst entsteht eine halbe Datei. Der naechste Lauf raeumt ihn auf.
  if ! api POST "/containers/$_kc/wait"; then
    KEYS_ERR="the copy did not finish in time ($(api_err))"
    return 1
  fi
  KEYS_RC=$(jq -r '.StatusCode // 1' "$RESP")
  remove_container "$_kc" || keys_warn "keys: could not remove the helper container $_kn, remove it by hand"
  [ "$KEYS_RC" = 0 ]
}

# Dieselbe Warnung nur einmal, nicht in jeder Runde.
KEYS_WARNED=""
keys_warn() {
  [ "$KEYS_WARNED" = "$1" ] && return 0
  KEYS_WARNED="$1"
  echo "$1"
}

# Den /keys-Mount des laufenden Containers in unser Override schreiben, damit er
# ein `docker compose down && up -d` uebersteht. 0 = erledigt, 1 = spaeter noch
# einmal versuchen.
migrate_keys_volume() {
  has_compose || return 0
  # Laufender Auftrag oder halber Tausch: nicht dazwischen.
  [ -f "$UPDATE_DIR/request.json" ] && return 1
  [ -f "$STATE_FILE" ] && return 1
  # Schon ausgedrueckt: nichts zu tun.
  keys_in_files && return 0
  # Fremdes oder von Hand ergaenztes Override: nicht anfassen, aber sagen.
  if [ -f "$OVERRIDE_FILE" ] && ! override_plain; then
    keys_warn "keys: $KEYS_DEST is in no compose file and $OVERRIDE_FILE was edited by hand; add the mount yourself, see docs/guides/secrets-at-rest.md"
    return 0
  fi
  _ksid=$(service_id 2>/dev/null || true)
  [ -n "$_ksid" ] || return 1
  api GET "/containers/$_ksid/json" || return 1
  _km=$(keys_mount "$RESP")
  _kproj=$(compose_project "$RESP")
  _ksvc=$(compose_service "$RESP")
  [ -n "$_km" ] || return 0
  # Anderes Compose-Projekt als unser eigenes: nicht unsere Datei.
  if [ -n "$_kproj" ] && [ -n "${SELF_PROJECT:-}" ] && [ "$_kproj" != "$SELF_PROJECT" ]; then
    keys_warn "keys: the service runs in the compose project $_kproj, not in $SELF_PROJECT; leaving $OVERRIDE_FILE alone"
    return 0
  fi
  [ -n "$_ksvc" ] && OVERRIDE_SERVICE="$_ksvc"
  _kt=$(printf '%s' "$_km" | cut -f1)
  _ks=$(printf '%s' "$_km" | cut -f2)
  [ -n "$_ks" ] || return 0
  # Bind oder benanntes Volume: nur festschreiben, nichts kopieren.
  if [ "$_kt" = bind ] || ! anon_volume "$_ks"; then
    render_override '' "$_ks" || return 1
    echo "keys: the key mount $_ks:$KEYS_DEST written to $OVERRIDE_FILE"
    return 0
  fi
  # Anonymes Volume: Inhalt in das benannte kopieren, dann festschreiben.
  if ! keys_volume_ready; then
    keys_warn "keys: cannot create the volume $KEYS_VOLUME: $(api_err)"
    return 1
  fi
  if ! copy_keys "$_ks"; then
    case "${KEYS_RC:-}" in
      3) keys_warn "keys: $KEYS_DEST holds no master.key right now, leaving it alone" ;;
      4) keys_warn "keys: the volume $KEYS_VOLUME already holds a different at-rest key (another JustDNS on this host?); set JUSTDNS_KEYS_VOLUME to a name of its own, nothing changed" ;;
      5) keys_warn "keys: the copy into $KEYS_VOLUME does not match the original, nothing written" ;;
      6) keys_warn "keys: could not write into the volume $KEYS_VOLUME, nothing written" ;;
      *) keys_warn "keys: could not copy the at-rest key into $KEYS_VOLUME (${KEYS_ERR:-exit ${KEYS_RC:-?}}), nothing changed" ;;
    esac
    return 1
  fi
  if ! render_override '' "$KEYS_VOLUME"; then
    keys_warn "keys: copied the at-rest key into $KEYS_VOLUME, but could not write $OVERRIDE_FILE"
    return 1
  fi
  echo "keys: at-rest key copied into the volume $KEYS_VOLUME and written to $OVERRIDE_FILE; the old volume $_ks stays as it is"
}

# prune_repo <repo> <laufender Tag> [Vorgaenger]: laufendes Image + Vorgaenger
# bleiben, alles andere der Repository geht, auch Images ohne Tag. Fehler (Image
# in Benutzung) werden ignoriert.
prune_repo() {
  docker images "$1" --format '{{.Tag}} {{.ID}}' 2>/dev/null |
    awk -v repo="$1" -v cur="$2" -v keep="${3:-}" -f "$PRUNE_AWK" |
    while read -r ref; do
      [ -n "$ref" ] || continue
      docker image rm "$ref" >/dev/null 2>&1 || true
    done
}

# Nach einem Update: neue Version + direkter Vorgaenger bleiben.
prune_old() {
  prune_repo "$IMAGE" "$1" "$2"
}

# Beim Start: alte JustDNS- und Updater-Images aufraeumen, je laufendes Image +
# Vorgaenger bleiben.
housekeeping() {
  hk_sid=$(service_id || true)
  if [ -n "$hk_sid" ] && api GET "/containers/$hk_sid/json"; then
    hk_ref=$(jq -r '.Config.Image // empty' "$RESP")
    case "$hk_ref" in
      "$IMAGE":*) prune_repo "$IMAGE" "${hk_ref#"$IMAGE":}" ;;
    esac
  fi
  self_info || return 0
  hk_repo="${SELF_IMAGE_REF%@*}"
  case "${hk_repo##*/}" in
    *:*) prune_repo "${hk_repo%:*}" "${hk_repo##*:}" ;;
  esac
}

# --- Vorabpruefung -------------------------------------------------------------

# preflight <version> <full 0|1> <ziel-json> [token]: Ergebnis als JSON.
# full=1 prueft zusaetzlich die Registry (Manifest), sonst zieht das Update ohnehin.
preflight() {
  : > "$WORK/problems"
  : > "$WORK/warnings"
  pf_container=""
  pf_nets='[]'
  if ! api_setup; then
    echo "Docker API not reachable or older than 1.40 (Docker 19.03)" >> "$WORK/problems"
  else
    sid=$(service_id || true)
    if [ -z "$sid" ]; then
      echo "JustDNS container not found; set JUSTDNS_CONTAINER on the updater to its name" >> "$WORK/problems"
    elif ! build_spec "$sid" "$IMAGE:$1" '[]' "$WORK/pf-spec.json"; then
      echo "$SPEC_ERR" >> "$WORK/problems"
    else
      pf_container=$(jq -r '.Name | ltrimstr("/")' "$WORK/old.json")
      if [ "$(jq -r '.HostConfig.AutoRemove // false' "$WORK/old.json")" = true ]; then
        echo "the container was started with --rm and would be deleted when stopped; start it without --rm" >> "$WORK/problems"
      fi
      jq -r '.notes[]' "$WORK/pf-spec.json" | grep -v '^ports published:' >> "$WORK/warnings" || true
      for suffix in "$OLD_SUFFIX" "$NEW_SUFFIX"; do
        if api GET "/containers/$(enc "$pf_container$suffix")/json"; then
          if [ "$(jq -r '.State.Running' "$RESP")" = true ]; then
            echo "a running container named $pf_container$suffix is in the way" >> "$WORK/problems"
          else
            echo "a leftover container $pf_container$suffix from an earlier update will be removed" >> "$WORK/warnings"
          fi
        fi
      done
      pf_nets=$(jq -c --argjson n "$(cat "$WORK/nets.json")" --argjson s "$(cat "$WORK/pf-spec.json")" '
        [.NetworkSettings.Networks // {} | to_entries[] | .key as $k
         | {name: $k, driver: ($n[$k].driver // "unknown"), ip: (.value.IPAddress // ""),
            fixed: ((((.value.IPAMConfig // {}).IPv4Address // "") != "")
                    or any($s.pin[]; .name == $k and ((.config.IPAMConfig // {}).IPv4Address // "") != ""))}]' \
        "$WORK/old.json")
    fi
  fi
  if [ "$2" = 1 ] && valid_version "$1"; then
    insecure=""
    case "$IMAGE" in localhost:*|localhost/*|127.0.0.1:*) insecure="--insecure" ;; esac
    # shellcheck disable=SC2086
    if ! out=$(timeout 45 docker manifest inspect $insecure "$IMAGE:$1" 2>&1); then
      if printf '%s' "$out" | grep -Eqi 'no such manifest|manifest unknown|not found'; then
        echo "image $IMAGE:$1 not found in the registry" >> "$WORK/problems"
      else
        echo "registry not reachable for the check: $(printf '%s' "$out" | head -n 1 | head -c 160)" >> "$WORK/warnings"
      fi
    fi
  fi
  avail=$(df -Pk "$DATA_DIR" 2>/dev/null | awk 'NR==2 {print $4}')
  if [ -n "$avail" ] && [ "$avail" -lt "$DISK_MIN_KB" ] 2>/dev/null; then
    echo "less than $((DISK_MIN_KB / 1024)) MB free on the data volume" >> "$WORK/problems"
  elif [ -n "$avail" ] && [ "$avail" -lt "$DISK_WARN_KB" ] 2>/dev/null; then
    echo "less than 1 GB free on the data volume" >> "$WORK/warnings"
  fi
  jq -n \
    --arg token "${4:-}" --arg version "$1" --arg container "$pf_container" \
    --arg api "$SERVER_API" --argjson nets "$pf_nets" --argjson at "$(now_ms)" \
    --rawfile problems "$WORK/problems" --rawfile warnings "$WORK/warnings" '
    ($problems | split("\n") | map(select(. != ""))) as $p
    | {token: $token, targetVersion: $version, ok: ($p | length == 0),
       problems: $p, warnings: ($warnings | split("\n") | map(select(. != ""))),
       container: $container, api: $api, networks: $nets, checkedAtMs: $at}' > "$3"
}

process_check() {
  req="$UPDATE_DIR/check-request.json"
  [ -f "$req" ] || return 0
  # Waehrend der Pruefung als .running sichtbar, damit die App nicht neu anfragt.
  run="$UPDATE_DIR/check-request.running"
  mv -f "$req" "$run" 2>/dev/null || return 0
  version=$(jq -r '.version // empty' "$run" 2>/dev/null || true)
  token=$(jq -r '.token // empty' "$run" 2>/dev/null || true)
  token=$(printf '%s' "$token" | tr -cd 'A-Za-z0-9_.:-' | head -c 64)
  valid_version "$version" || version=""
  preflight "$version" 1 "$WORK/check.json" "$token"
  put_file "$UPDATE_DIR/check.json" < "$WORK/check.json"
  rm -f "$run"
  echo "check for ${version:-?}: $(jq -c '{ok, problems, warnings}' "$WORK/check.json")"
}

# --- Update ----------------------------------------------------------------------

process_request() {
  req="$UPDATE_DIR/request.json"
  [ -f "$req" ] || return 0

  version=$(jq -r '.version // empty' "$req" 2>/dev/null || true)
  # Erst den Updater auf die Zielversion heben; der neue findet den Auftrag noch
  # vor und fuehrt ihn mit seiner Logik aus. Klappt das nicht, macht dieser weiter.
  if valid_version "$version"; then
    self_first "$version" || true
    # Der neue Updater hat den Auftrag schon genommen.
    [ -f "$req" ] || return 0
  fi
  # Consume the request first, so a bad one never loops forever.
  rm -f "$req"

  if ! valid_version "$version"; then
    write_status failed "invalid version" ""
    return 0
  fi

  write_status checking "checking before the update" "$version"
  preflight "$version" 0 "$WORK/pre.json"
  if [ "$(jq -r '.ok' "$WORK/pre.json")" != true ]; then
    write_status failed "check before the update failed: $(jq -r '.problems | join("; ")' "$WORK/pre.json")" "$version"
    return 0
  fi
  sid=$(service_id)

  # The version running right now becomes the predecessor we keep after the
  # update; everything older than it is pruned automatically.
  api GET "/containers/$sid/json" || true
  prev_ref=$(jq -r '.Config.Image // empty' "$RESP" 2>/dev/null || echo "")
  prev_tag=${prev_ref##*:}
  # Tag pinned in .env before the update, restored on failure (may be empty).
  prev_env_tag=$(get_tag)

  # Kein Downgrade per Auftrag (der kommt von der App, /data ist ihr Gebiet).
  if [ "${JUSTDNS_UPDATE_ALLOW_DOWNGRADE:-0}" != 1 ] && ver_lt "$version" "$prev_tag"; then
    write_status failed "refusing to go back from $prev_tag to $version" "$version"
    return 0
  fi

  write_status pulling "pulling $IMAGE:$version" "$version"
  if ! timeout "$PULL_TIMEOUT" docker pull "$IMAGE:$version"; then
    write_status failed "pull failed" "$version"
    return 0
  fi
  ips_before=$(lan_ips "$sid")
  set_tag "$version"

  ports=$(ports_json)
  if ! build_spec "$sid" "$IMAGE:$version" "$ports" "$WORK/spec.json"; then
    restore_tag "$prev_env_tag"
    write_status failed "$SPEC_ERR" "$version"
    return 0
  fi
  ports_added=$(jq -r '.added_ports | join(" ")' "$WORK/spec.json")
  ports_live=$(jq -r '.published_ports | join(" ")' "$WORK/spec.json")
  jq -r '.notes[]' "$WORK/spec.json" | sed 's/^/note: /' || true

  write_status recreating "recreating $SERVICE" "$version"
  rc=0
  clone_swap "$sid" "$WORK/spec.json" "$version" || rc=$?

  # Start mit einem der Ports gescheitert (belegt): genau den merken und ohne
  # ihn erneut, der Dashboard-Port fliegt zuletzt. Die uebrigen bleiben also
  # erhalten, statt dass ein belegtes 80 oder 443 auch 9443 kostet.
  while [ "$rc" = 2 ] && [ -n "$ports_added" ] && [ "$SWAP_STEP" = start ]; do
    drop=$(busy_port "$SWAP_ERR" "$ports_added")
    [ -n "$drop" ] || break
    echo "start with published port $drop failed ($SWAP_ERR), retrying without it"
    decline_port "$drop"
    ports=$(ports_json)
    build_spec "$sid" "$IMAGE:$version" "$ports" "$WORK/spec.json" || break
    ports_added=$(jq -r '.added_ports | join(" ")' "$WORK/spec.json")
    ports_live=$(jq -r '.published_ports | join(" ")' "$WORK/spec.json")
    rc=0
    clone_swap "$sid" "$WORK/spec.json" "$version" || rc=$?
  done

  case "$rc" in
    0)
      write_override "$ports_live"
      # Kein Port veroeffentlicht (macvlan/ipvlan, host, alle abgelehnt):
      # eigenes Override weg, es wuerde dem naechsten `up` nur widersprechen.
      # Kein Mount drin: dann ist die Datei ohne Ports leer und kann weg.
      [ -z "$ports_live" ] && override_plain && [ -z "$(override_section volumes)" ] &&
        rm -f "$OVERRIDE_FILE"
      portfix_reset
      update_done "$version" "$prev_tag" "$ips_before"
      self_update "$version"
      ;;
    1)
      restore_tag "$prev_env_tag"
      write_status failed "$SWAP_ERR; nothing was changed" "$version"
      ;;
    2)
      restore_tag "$prev_env_tag"
      write_status rolled_back "update to $version failed ($SWAP_ERR), rolled back to ${prev_env_tag:-$prev_tag}" "$version"
      ;;
    4)
      # Neuer laeuft weiter, .env bleibt auf der neuen Version.
      write_status failed "update to $version failed ($SWAP_ERR); the previous container is gone, the new one was kept" "$version"
      ;;
    *)
      restore_tag "$prev_env_tag"
      write_status failed "update to $version failed ($SWAP_ERR) and the rollback failed too; start the container ${name:-$SERVICE}$OLD_SUFFIX by hand" "$version"
      ;;
  esac
}

# Success: prune, report, flag a changed macvlan/ipvlan address.
update_done() {
  # Keep only the new version and its predecessor; drop anything older.
  prune_old "$1" "$2"
  ips_after=$(lan_ips "$(service_id)")
  if [ -n "$3" ] && [ -n "$ips_after" ] && [ "$3" != "$ips_after" ]; then
    write_status done "updated to $1, address changed: $3 -> $ips_after" "$1" "$3" "$ips_after"
  else
    write_status done "updated to $1" "$1"
  fi
}

# --- Selbstupdate des Sidecars --------------------------------------------------

# Neuen Updater in Version $1 starten, er entfernt diesen (JUSTDNS_UPDATER_TAKEOVER).
# Kehrt nur zurueck, wenn nichts zu tun war oder die Uebernahme scheiterte; bei
# Erfolg endet dieser Container waehrend des Wartens. Fehlschlag: alter bleibt.
self_replace() {
  self_info || { echo "self-update: own container not found, skipped"; return 0; }
  repo="${SELF_IMAGE_REF%@*}"
  case "${repo##*/}" in
    *:*) repo="${repo%:*}" ;;
  esac
  ref="$repo:$1"
  # Kurz halten: haengt die Registry, soll das eigentliche Update nicht warten.
  if ! timeout "${JUSTDNS_UPDATER_SELF_PULL_TIMEOUT:-120}" docker pull "$ref" >/dev/null 2>&1; then
    echo "self-update: $ref not available, keeping the current updater"
    return 0
  fi
  if ! api GET "/images/$ref/json"; then
    return 0
  fi
  new_img=$(jq -r '.Id' "$RESP")
  if [ "$new_img" = "$SELF_IMAGE_ID" ]; then
    return 0
  fi
  if [ "$(jq -r --arg l "$TAKEOVER_LABEL" '.Config.Labels[$l] // empty' "$RESP")" != 1 ]; then
    echo "self-update: $ref cannot take over, keeping the current updater"
    docker image rm "$ref" >/dev/null 2>&1 || true
    return 0
  fi
  # Version im Image muss zum Tag passen und darf nicht aelter sein.
  nv=$(jq -r '[.Config.Env // [] | .[] | select(startswith("JUSTDNS_UPDATER_VERSION="))
      | ltrimstr("JUSTDNS_UPDATER_VERSION=")] | first // empty' "$RESP")
  if valid_version "$nv"; then
    ov=$(own_version)
    if [ "$nv" != "$1" ] || { [ -n "$ov" ] && ver_lt "$nv" "$ov"; }; then
      echo "self-update: $ref carries version $nv, keeping the current updater"
      return 0
    fi
  fi
  if ! build_spec "$SELF_ID" "$ref" false "$WORK/self.json"; then
    echo "self-update: $SPEC_ERR"
    return 0
  fi
  # Name ohne Tausch-Zusatz, falls eine fruehere Uebernahme ihn nicht abgelegt hat.
  base="${SELF_NAME%"$NEW_SUFFIX"}"
  jq --arg id "$SELF_ID" --arg name "$base" '.create.Env = ([(.create.Env // [])[]
      | select(startswith("JUSTDNS_UPDATER_TAKEOVER=") or startswith("JUSTDNS_UPDATER_NAME=") | not)]
      + ["JUSTDNS_UPDATER_TAKEOVER=\($id)", "JUSTDNS_UPDATER_NAME=\($name)"]) | .create' \
    "$WORK/self.json" > "$WORK/self-create.json"
  remove_leftover "$base$NEW_SUFFIX" || return 0
  if ! api POST "/containers/create?name=$(enc "$base$NEW_SUFFIX")" "$WORK/self-create.json"; then
    echo "self-update: create failed: $(api_err)"
    return 0
  fi
  next=$(jq -r '.Id' "$RESP")
  count=$(jq '.connect | length' "$WORK/self.json")
  idx=0
  while [ "$idx" -lt "$count" ]; do
    net=$(jq -r ".connect[$idx].name" "$WORK/self.json")
    jq -c --arg id "$next" ".connect[$idx] | {Container: \$id, EndpointConfig: .config}" "$WORK/self.json" > "$WORK/con.json"
    api POST "/networks/$(enc "$net")/connect" "$WORK/con.json" || true
    idx=$((idx + 1))
  done
  echo "self-update: starting the updater $ref, it takes over from here"
  if ! api POST "/containers/$next/start"; then
    echo "self-update: start failed: $(api_err)"
    remove_container "$next" || true
    return 0
  fi
  # Der neue entfernt uns. Leben wir nach 90 s noch, hat er nicht uebernommen.
  sleep 90
  echo "self-update: the new updater did not take over, removing it"
  remove_container "$next" || true
}

# Eigene Version: Datei im Image, dann JUSTDNS_UPDATER_VERSION, sonst Tag; leer wenn
# unbekannt (lokaler Build ohne Version).
own_version() {
  _v=$(head -n1 /usr/local/lib/justdns-updater/version 2>/dev/null || true)
  if valid_version "$_v"; then
    echo "$_v"
    return 0
  fi
  if valid_version "${JUSTDNS_UPDATER_VERSION:-}"; then
    echo "$JUSTDNS_UPDATER_VERSION"
    return 0
  fi
  _v="${SELF_IMAGE_REF%@*}"
  case "${_v##*/}" in
    *:*) _v="${_v##*:}" ;;
    *) _v="" ;;
  esac
  valid_version "$_v" && echo "$_v"
  return 0
}

# Nach erfolgreichem Update: Sidecar auf dieselbe Version heben (falls nicht
# schon vorher geschehen).
self_update() {
  [ "${JUSTDNS_UPDATER_SELFUPDATE:-1}" = 1 ] || return 0
  [ "$(own_version)" = "$1" ] && return 0
  self_replace "$1" || true
}

# Version des laufenden JustDNS: APP_VERSION aus dem Image (nicht aus dem
# Container, dort kann sie fest gespeichert und veraltet sein), sonst Tag. Auch
# bei :latest/:beta (Watchtower) bekannt.
justdns_version() {
  _sid=$(service_id 2>/dev/null || true)
  [ -n "$_sid" ] || return 0
  api GET "/containers/$_sid/json" || return 0
  cp "$RESP" "$WORK/jv.json"
  _v=""
  _img=$(jq -r '.Image // empty' "$WORK/jv.json")
  if [ -n "$_img" ] && api GET "/images/$_img/json"; then
    _v=$(jq -r '[.Config.Env // [] | .[] | select(startswith("APP_VERSION="))
        | ltrimstr("APP_VERSION=")] | first // empty' "$RESP")
  fi
  if ! valid_version "$_v"; then
    _v=$(jq -r '.Config.Image // ""' "$WORK/jv.json")
    _v="${_v%@*}"
    case "${_v##*/}" in
      *:*) _v="${_v##*:}" ;;
      *) _v="" ;;
    esac
  fi
  valid_version "$_v" && echo "$_v"
  return 0
}

# Vor einem Update: Updater zuerst auf die Zielversion heben. Pro Version nur ein
# Versuch je Container, nie rueckwaerts.
self_first() {
  [ "${JUSTDNS_UPDATER_SELFUPDATE:-1}" = 1 ] || return 0
  [ "$(cat "$STATE_DIR/self-first" 2>/dev/null)" = "$1" ] && return 0
  self_info || return 0
  printf '%s' "$1" > "$STATE_DIR/self-first"
  own=$(own_version)
  [ "$own" = "$1" ] && return 0
  if [ -n "$own" ] && ! ver_lt "$own" "$1"; then
    return 0
  fi
  # Nie unter den laufenden JustDNS-Stand (Auftrag kommt von der App).
  cur=$(justdns_version)
  if [ -n "$cur" ] && ver_lt "$1" "$cur"; then
    return 0
  fi
  write_status checking "updating the updater to $1 first" "$1"
  self_replace "$1" || true
}

# Im Leerlauf: JustDNS ist neuer als der Updater (z. B. von Hand aktualisiert),
# dann Updater nachziehen. Version kommt vom Container, kein Registry-Lesen.
SYNC_NEXT=0
SYNC_TRIED=""
SYNC_TRIED_AT=0
idle_sync() {
  [ "${JUSTDNS_UPDATER_SELFUPDATE:-1}" = 1 ] || return 0
  _now=$(date +%s)
  [ "$_now" -ge "$SYNC_NEXT" ] || return 0
  SYNC_NEXT=$((_now + SYNC_SECS))
  # Laufender Auftrag oder halber Tausch: nicht dazwischen.
  [ -f "$UPDATE_DIR/request.json" ] && return 0
  [ -f "$STATE_FILE" ] && return 0
  tag=$(justdns_version)
  valid_version "$tag" || return 0
  # Fehlversuch: erst nach 6 h wieder (Registry kurz weg).
  [ "$tag" = "$SYNC_TRIED" ] && [ "$_now" -lt $((SYNC_TRIED_AT + 21600)) ] && return 0
  self_info || return 0
  own=$(own_version)
  [ "$own" = "$tag" ] && return 0
  if [ -n "$own" ] && ! ver_lt "$own" "$tag"; then
    return 0
  fi
  SYNC_TRIED="$tag"
  SYNC_TRIED_AT="$_now"
  echo "updater ${own:-(untagged)} is behind JustDNS $tag, updating itself"
  self_replace "$tag" || true
}

# Im Leerlauf: fehlt einem gewollten Port die Veroeffentlichung, traegt er sich
# in die Override-Datei ein. Ein spaeteres `docker compose up -d` holt ihn dann
# nach, ohne auf die naechste Version zu warten; den laufenden Container legt
# das nicht neu an, dafuer waere ein Neustart des Dienstes noetig.
# Nur wenn der Host-Port frei ist: haelt ihn ein anderer Container, wuerde das
# naechste `up` nicht mehr starten.
# Fehlende Ports sofort nachziehen: denselben Container noch einmal anlegen,
# mit demselben Image und derselben Version, nur mit den Ports dazu. Derselbe
# Weg wie beim Update, also mit Rollback, wenn der neue nicht hochkommt.
# $1 Container-Id, $2 die fehlenden Ports (Leerzeichen getrennt).
portfix_swap() {
  # Mit --rm waere der alte Container nach dem Stop weg: nichts anfassen.
  [ "$(jq -r '.HostConfig.AutoRemove // false' "$WORK/idle.json")" = true ] && return 0
  # Version festnageln. Der Tag kann inzwischen auf ein neueres Image zeigen,
  # die Automatik darf aber nichts aktualisieren: dann die Image-ID nehmen.
  _pfref=$(jq -r '.Config.Image // empty' "$WORK/idle.json")
  _pfimg=$(jq -r '.Image' "$WORK/idle.json")
  if [ -z "$_pfref" ] || ! api GET "/images/$_pfref/json" ||
    [ "$(jq -r '.Id' "$RESP")" != "$_pfimg" ]; then
    _pfref="$_pfimg"
  fi
  # Nur die hier geprueften Ports: ein belegter wuerde den Start kosten.
  _pfports=$(for _pp in $2; do printf '%s
' "$_pp"; done |
    jq -Rsc 'split("
") | map(select(length > 0))')
  if ! build_spec "$1" "$_pfref" "$_pfports" "$WORK/pf-swap.json"; then
    echo "ports: cannot prepare $SERVICE for the missing port(s) $2: $SPEC_ERR"
    portfix_mark "$2"
    return 0
  fi
  _pfadd=$(jq -r '.added_ports | join(" ")' "$WORK/pf-swap.json")
  if [ -z "$_pfadd" ]; then
    portfix_mark "$2"
    return 0
  fi
  # Vor dem Tausch merken: wie es auch ausgeht, kein zweiter Anlauf von selbst.
  portfix_mark "$_pfadd"
  _pfver=$(jq -r '.Config.Image // "" | split(":") | last' "$WORK/idle.json")
  echo "ports: $_pfadd not published, recreating $SERVICE with it (same version $_pfver)"
  _pfrc=0
  clone_swap "$1" "$WORK/pf-swap.json" "$_pfver" || _pfrc=$?
  case "$_pfrc" in
    0) echo "ports: $SERVICE now publishes $_pfadd" ;;
    2)
      _pfbusy=$(busy_port "$SWAP_ERR" "$_pfadd")
      [ -n "$_pfbusy" ] && decline_port "$_pfbusy"
      echo "ports: could not publish $_pfadd ($SWAP_ERR), rolled back to the running container${_pfbusy:+; port $_pfbusy declined}"
      ;;
    1) echo "ports: could not publish $_pfadd ($SWAP_ERR), nothing changed" ;;
    *) echo "ports: could not publish $_pfadd ($SWAP_ERR), rollback failed (rc=$_pfrc)" ;;
  esac
  return 0
}

PORTS_NEXT=0
idle_ports() {
  has_compose || return 0
  _now=$(date +%s)
  [ "$_now" -ge "$PORTS_NEXT" ] || return 0
  PORTS_NEXT=$((_now + SYNC_SECS))
  # Laufender Auftrag oder halber Tausch: nicht dazwischen.
  [ -f "$UPDATE_DIR/request.json" ] && return 0
  [ -f "$STATE_FILE" ] && return 0
  _want=$(wanted_ports)
  [ -n "$_want" ] || return 0
  _sid=$(service_id 2>/dev/null || true)
  [ -n "$_sid" ] || return 0
  api GET "/containers/$_sid/json" || return 0
  cp "$RESP" "$WORK/idle.json"
  # host/none/container-Netz: da gibt es nichts zu veroeffentlichen.
  case "$(jq -r '.HostConfig.NetworkMode // ""' "$WORK/idle.json")" in
    host|none|container:*) return 0 ;;
  esac
  # macvlan/ipvlan: der Container hat seine eigene Adresse, Ports sind dort
  # nicht vorgesehen (dieselbe Regel wie in der Spec).
  net_json "$WORK/idle.json" > "$WORK/idle-nets.json" || return 0
  [ "$(jq -r 'length > 0 and ([.[].driver] | all(. == "macvlan" or . == "ipvlan" or . == "host" or . == "null"))' \
      "$WORK/idle-nets.json")" = true ] && return 0
  # Schon gebundene Host-Ports des Containers und die aller anderen.
  _bound=$(jq -r '[(.HostConfig.PortBindings // {})[] | (. // [])[] | .HostPort // empty] | join(" ")' "$WORK/idle.json")
  api GET "/containers/json" || return 0
  _used=$(jq -r --arg id "$_sid" \
    '[.[] | select(.Id != $id) | (.Ports // [])[] | select(.PublicPort != null) | .PublicPort | tostring] | unique | join(" ")' "$RESP")
  _add=''
  for _ip in $_want; do
    _skip=0
    for _b in $_bound $_used; do
      [ "$_ip" = "$_b" ] && _skip=1
    done
    [ "$_skip" = 1 ] && continue
    _add="$_add $_ip"
  done
  [ -n "$_add" ] || return 0
  write_override "$_add"
  [ "$PORTFIX_AUTO" = 1 ] || return 0
  _todo=$(portfix_pending "$_add" | tr '
' ' ' | sed 's/ *$//')
  [ -n "$_todo" ] || return 0
  portfix_swap "$_sid" "$_todo"
}

# Im Leerlauf, bis es sitzt: der Sidecar laeuft oft vor dem Dienst an.
KEYS_NEXT=0
KEYS_DONE=0
idle_keys() {
  [ "$KEYS_DONE" = 1 ] && return 0
  _now=$(date +%s)
  [ "$_now" -ge "$KEYS_NEXT" ] || return 0
  KEYS_NEXT=$((_now + 60))
  if migrate_keys_volume; then
    KEYS_DONE=1
  fi
  return 0
}

# Beim Start eines neuen Sidecars: alten entfernen, dessen Namen uebernehmen.
takeover() {
  [ -n "${JUSTDNS_UPDATER_TAKEOVER:-}" ] || return 0
  self_info || return 0
  # Kein Tag in .env: setzt ein spaeteres compose up den Updater zurueck, zieht
  # idle_sync ihn wieder nach.
  if [ "$JUSTDNS_UPDATER_TAKEOVER" != "$SELF_ID" ]; then
    _n=0
    while :; do
      if api GET "/containers/$(enc "$JUSTDNS_UPDATER_TAKEOVER")/json"; then
        [ "$_n" = 0 ] && echo "taking over from the previous updater"
        remove_container "$JUSTDNS_UPDATER_TAKEOVER" && break
        [ $((_n % 30)) = 0 ] && echo "takeover: could not remove the previous updater: $(api_err)"
      elif [ "$API_CODE" = 404 ]; then
        break
      fi
      # Alter lebt noch: nichts anfassen, sonst laufen zwei Updater. Er entfernt
      # diesen nach 90 s und macht selbst weiter.
      _n=$((_n + 1))
      sleep 5
    done
  fi
  want="${JUSTDNS_UPDATER_NAME:-}"
  if [ -n "$want" ] && [ "$SELF_NAME" != "$want" ]; then
    if api POST "/containers/$SELF_ID/rename?name=$(enc "$want")"; then
      SELF_NAME="$want"
    else
      echo "takeover: rename failed: $(api_err)"
    fi
  fi
}

echo "justdns-updater watching $UPDATE_DIR (image $IMAGE, service $SERVICE)"
daemon_checked=0
daemon_ready=0
started=0
while true; do
  # No heartbeat while the host daemon is unusable: the UI then shows the
  # manual update instead of queuing a request nothing can run. Rechecked ~5 min.
  if [ "$daemon_checked" -le 0 ]; then
    if daemon_ok; then
      daemon_ready=1
    else
      [ "$daemon_ready" = 1 ] || echo "justdns-updater: Docker host not reachable or too old (needs Docker 19.03 / API 1.40 or newer); one-click updates stay off" >&2
      daemon_ready=0
    fi
    daemon_checked=$((300 / INTERVAL))
  fi
  daemon_checked=$((daemon_checked - 1))
  if [ "$daemon_ready" != 1 ]; then
    rm -f "$WORK/beat-on"
    sleep "$INTERVAL"
    continue
  fi
  if [ ! -f "$WORK/beat-on" ]; then
    : > "$WORK/beat-on"
    beat || true
  fi
  if [ "$started" = 0 ]; then
    started=1
    takeover || true
    migrate_ports_marker || true
    recover_swap || true
    housekeeping || true
  fi
  process_check || true
  process_request || true
  idle_sync || true
  idle_ports || true
  idle_keys || true
  publish_log || true
  sleep "$INTERVAL"
done
