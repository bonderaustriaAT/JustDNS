#!/bin/sh
# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# The updater sidecar loop. Every few seconds it writes a heartbeat (so the UI
# knows a one-click update is possible) and, if the dashboard has written a
# request, performs it and reports progress — all through small JSON files on the
# shared data volume. Only a version string ever crosses from the app; the image
# repository is fixed in the environment, so the app cannot steer this at an
# arbitrary image.
set -eu

DATA_DIR="${JUSTDNS_DATA_DIR:-/data}"
UPDATE_DIR="$DATA_DIR/update"
IMAGE="${JUSTDNS_IMAGE:?set JUSTDNS_IMAGE}"
SERVICE="${JUSTDNS_SERVICE:-justdns}"
COMPOSE_FILE="${JUSTDNS_COMPOSE_FILE:-/project/docker-compose.yml}"
ENV_FILE="${JUSTDNS_ENV_FILE:-/project/.env}"
INTERVAL="${JUSTDNS_UPDATE_POLL:-10}"
# Seconds to wait for the new container to report healthy before rolling back.
HEALTH_TIMEOUT="${JUSTDNS_UPDATE_HEALTH_TIMEOUT:-120}"
# Upper bound for one image pull.
PULL_TIMEOUT="${JUSTDNS_UPDATE_PULL_TIMEOUT:-600}"
# An override file we may drop next to the compose file to publish the block
# page's web ports (80/443) without the operator editing their own compose.
# See ensure_blockpage_ports.
OVERRIDE_FILE="$(dirname "$COMPOSE_FILE")/docker-compose.override.yml"

mkdir -p "$UPDATE_DIR"

# Mirror all output with a UTC time stamp into $UPDATE_DIR/updater.log, so the
# support bundle can include it. At LOG_MAX_BYTES the file moves to .1 (one old
# copy kept), so it never grows past twice that.
LOG_FILE="$UPDATE_DIR/updater.log"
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
  # On exit: close the pipe, let the reader write the last lines.
  trap 'exec >&- 2>&-; wait "$log_pid" 2>/dev/null' EXIT
}
start_log

now_ms() { echo "$(( $(date +%s) * 1000 ))"; }

# Write status.json atomically: phase, message, target version, optional IP
# change (previous, current) on macvlan/ipvlan.
write_status() {
  tmp="$UPDATE_DIR/status.json.tmp"
  extra=""
  if [ -n "${4:-}" ] || [ -n "${5:-}" ]; then
    extra=",\"ipBefore\":\"${4:-}\",\"ipAfter\":\"${5:-}\""
  fi
  cat > "$tmp" <<EOF
{"phase":"$1","message":"$2","targetVersion":"$3","updatedAtMs":$(now_ms)$extra}
EOF
  mv "$tmp" "$UPDATE_DIR/status.json"
  echo "phase $1 ($3): $2"
}

# Accept a plain release version or a pre-release (vX.Y.Z-rcN) for the beta
# channel, so nothing odd reaches docker.
valid_version() { echo "$1" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+(-rc[0-9]+)?$'; }

# Pin JUSTDNS_TAG in the env file so the recreate uses the new image.
set_tag() {
  touch "$ENV_FILE"
  if grep -q '^JUSTDNS_TAG=' "$ENV_FILE"; then
    sed -i "s|^JUSTDNS_TAG=.*|JUSTDNS_TAG=$1|" "$ENV_FILE"
  else
    echo "JUSTDNS_TAG=$1" >> "$ENV_FILE"
  fi
}

# Marker: block page ports broke an update once, never add them again.
NO_PORTS_MARKER="$UPDATE_DIR/no-blockpage-ports"

compose() {
  if [ -f "$OVERRIDE_FILE" ]; then
    docker compose -f "$COMPOSE_FILE" -f "$OVERRIDE_FILE" --env-file "$ENV_FILE" "$@"
  else
    docker compose -f "$COMPOSE_FILE" --env-file "$ENV_FILE" "$@"
  fi
}

# Container ID of the service (compose label first, then the container name).
service_cid() {
  cid=$(compose ps -q "$SERVICE" 2>/dev/null | head -n 1)
  [ -n "$cid" ] || cid=$(docker inspect --format '{{.Id}}' "$SERVICE" 2>/dev/null || true)
  echo "$cid"
}

# Driver per attached network, one "name driver" line each.
net_drivers() {
  [ -n "$1" ] || return 0
  docker inspect --format '{{range $k, $v := .NetworkSettings.Networks}}{{println $k}}{{end}}' "$1" 2>/dev/null |
    while read -r net; do
      [ -n "$net" ] || continue
      drv=$(docker network inspect --format '{{.Driver}}' "$net" 2>/dev/null || echo unknown)
      echo "$net $drv"
    done
}

# 0 when the container sits only on macvlan/ipvlan/host networks (no port
# publishing possible or needed). Unknown state counts as publishable.
no_publish_net() {
  drivers=$(net_drivers "$1")
  [ -n "$drivers" ] || return 1
  echo "$drivers" | while read -r _net drv; do
    case "$drv" in
      macvlan|ipvlan|host|null) ;;
      *) echo publish ;;
    esac
  done | grep -q publish && return 1
  return 0
}

# "net=ip" list of macvlan/ipvlan addresses, sorted, for the IP change check.
lan_ips() {
  [ -n "$1" ] || return 0
  net_drivers "$1" | while read -r net drv; do
    case "$drv" in
      macvlan|ipvlan)
        ip=$(docker inspect --format "{{with index .NetworkSettings.Networks \"$net\"}}{{.IPAddress}}{{end}}" "$1" 2>/dev/null || true)
        [ -n "$ip" ] && echo "$net=$ip"
        ;;
    esac
  done | sort | tr '
' ' ' | sed 's/ $//' | tr -cd 'A-Za-z0-9_.:= -'
}

# Our own override, recognised by its marker line.
own_override() {
  [ -f "$OVERRIDE_FILE" ] && head -n 1 "$OVERRIDE_FILE" 2>/dev/null | grep -q '^# justdns-blockpage-ports:'
}

# Make sure the block page's web ports (80/443) are published, so a blocked
# domain reaches the page after an update with nothing for the operator to do.
# Host port publishing lives in the compose file, not the image, so this is the
# only place it can happen (the sidecar owns the compose directory). We do it the
# least invasive way: unless the base compose already maps these ports — or uses
# host networking, where published ports are invalid — we drop a small, clearly
# marked override next to it. Compose concatenates `ports`, so the service keeps
# all its other ports. Best-effort: any failure is ignored and the recreate runs.
ensure_blockpage_ports() {
  [ -f "$COMPOSE_FILE" ] || return 0
  # macvlan/ipvlan/host only: drop our override, leave everything else.
  if no_publish_net "$1"; then
    if own_override; then
      rm -f "$OVERRIDE_FILE"
    fi
    return 0
  fi
  # Ports broke an earlier update here: stay without them.
  [ -f "$NO_PORTS_MARKER" ] && return 0
  # Host networking: ports cannot be published; leave the compose untouched.
  if grep -Eq 'network_mode:[[:space:]]*"?host' "$COMPOSE_FILE" 2>/dev/null; then
    return 0
  fi
  # Already published (base file or a hand-written mapping)? Nothing to do. The
  # anchors keep 8080:8080 / 8443:8443 from counting as 80:80 / 443:443.
  if grep -Eq '(^|[^0-9])(80:80|443:443)([^0-9]|$)' "$COMPOSE_FILE" 2>/dev/null; then
    return 0
  fi
  # Any override already in place (ours or the operator's)? Nothing to do.
  [ -f "$OVERRIDE_FILE" ] && return 0
  override_created=1
  cat > "$OVERRIDE_FILE" <<EOF
# justdns-blockpage-ports: added automatically by justdns-updater so the custom
# block page is reachable on ports 80/443 after an update, with nothing for you
# to do. Delete this file and recreate the service if you do not use the block
# page (or if ports 80/443 are needed by something else on this host).
services:
  $SERVICE:
    ports:
      - "80:80/tcp"
      - "443:443/tcp"
EOF
}

# Keep only the current and the immediately-previous image, removing everything
# older, so the host always holds exactly those two (the update is the current,
# the predecessor stays as an instant rollback). Errors (e.g. an in-use image)
# are ignored.
prune_old() {
  current="$1"
  keep="$2"
  docker images "$IMAGE" --format '{{.Tag}}' | sort -u | while read -r tag; do
    [ -n "$tag" ] || continue
    [ "$tag" = "$current" ] && continue
    [ "$tag" = "$keep" ] && continue
    docker image rm "$IMAGE:$tag" >/dev/null 2>&1 || true
  done
}

process_request() {
  req="$UPDATE_DIR/request.json"
  [ -f "$req" ] || return 0

  version=$(jq -r '.version // empty' "$req" 2>/dev/null || true)
  # Consume the request first, so a bad one never loops forever.
  rm -f "$req"

  if ! valid_version "$version"; then
    write_status failed "invalid version" ""
    return 0
  fi

  # The version running right now becomes the predecessor we keep after the
  # update; everything older than it is pruned automatically.
  prev_ref=$(docker inspect --format '{{.Config.Image}}' "$SERVICE" 2>/dev/null || echo "")
  prev_tag=${prev_ref##*:}
  # Tag pinned in .env before the update, restored on failure (may be empty).
  prev_env_tag=$(get_tag)

  write_status pulling "pulling $IMAGE:$version" "$version"
  if ! timeout "$PULL_TIMEOUT" docker pull "$IMAGE:$version"; then
    write_status failed "pull failed" "$version"
    return 0
  fi
  set_tag "$version"
  prev_cid=$(service_cid)
  ips_before=$(lan_ips "$prev_cid")
  override_created=0
  ensure_blockpage_ports "$prev_cid" || true
  write_status recreating "recreating $SERVICE" "$version"
  up_ok=0
  if compose up -d "$SERVICE"; then
    up_ok=1
    if wait_healthy; then
      update_done "$version" "$prev_tag" "$ips_before"
      return 0
    fi
  fi

  # Recreate refused with the override from this run (port taken): once more
  # without it, then never again.
  if [ "$override_created" = 1 ]; then
    rm -f "$OVERRIDE_FILE"
    override_created=0
    if [ "$up_ok" = 0 ] && compose up -d "$SERVICE" && wait_healthy; then
      rm -f "$NO_PORTS_MARKER"
      : > "$NO_PORTS_MARKER" 2>/dev/null || true
      update_done "$version" "$prev_tag" "$ips_before"
      return 0
    fi
  fi

  # Recreate failed or the new container never got healthy: back to the old tag.
  restore_tag "$prev_env_tag"
  if [ -n "$prev_env_tag$prev_tag" ] && compose up -d "$SERVICE"; then
    write_status rolled_back "update to $version failed, rolled back to ${prev_env_tag:-$prev_tag}" "$version"
  else
    write_status failed "recreate failed" "$version"
  fi
}

# Success: prune, report, flag a changed macvlan/ipvlan address.
update_done() {
  # Keep only the new version and its predecessor; drop anything older.
  prune_old "$1" "$2"
  ips_after=$(lan_ips "$(service_cid)")
  if [ -n "$3" ] && [ -n "$ips_after" ] && [ "$3" != "$ips_after" ]; then
    write_status done "updated to $1, address changed: $3 -> $ips_after" "$1" "$3" "$ips_after"
  else
    write_status done "updated to $1" "$1"
  fi
}

# Current JUSTDNS_TAG in the env file, empty when unset.
get_tag() {
  [ -f "$ENV_FILE" ] || return 0
  sed -n 's/^JUSTDNS_TAG=//p' "$ENV_FILE" | tail -n 1
}

# Put the pre-update tag back; drop the line when there was none.
restore_tag() {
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

# Poll the recreated container until healthy. No healthcheck: running counts.
# Fails on unhealthy, exited/dead or timeout.
wait_healthy() {
  waited=0
  while [ "$waited" -lt "$HEALTH_TIMEOUT" ]; do
    cid=$(compose ps -q "$SERVICE" 2>/dev/null | head -n 1)
    if [ -n "$cid" ]; then
      state=$(docker inspect --format '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{else}}none{{end}}' "$cid" 2>/dev/null || echo "missing missing")
      run=${state%% *}
      health=${state#* }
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
    fi
    sleep 5
    waited=$((waited + 5))
  done
  return 1
}

# Features this updater understands, advertised in every heartbeat so the app can
# tell an older sidecar apart from a current one. `rc` means valid_version accepts
# a `-rcN` pre-release; without it the app knows not to queue a beta update this
# sidecar would reject. `netports`: no port override on macvlan/ipvlan/host,
# retry without it. `log`: writes updater.log for the support bundle. Append new
# capability names here as they are added.
if [ "$LOG_ON" = 1 ]; then
  FEATURES='["rc","netports","log"]'
else
  FEATURES='["rc","netports"]'
fi

# Host daemon reachable with an API this CLI speaks (>= 1.40, Docker 19.03).
daemon_ok() {
  docker version --format '{{.Server.APIVersion}}' >/dev/null 2>&1
}

echo "justdns-updater watching $UPDATE_DIR (image $IMAGE, service $SERVICE)"
daemon_checked=0
daemon_ready=0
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
    sleep "$INTERVAL"
    continue
  fi
  # Write the heartbeat atomically (tmp + rename), like write_status: the app reads
  # its contents for the feature list, so a reader must never catch a half-written
  # file and mistake it for a sidecar without the capability.
  beat_tmp="$UPDATE_DIR/updater.json.tmp"
  if printf '{"ts":%s,"features":%s}\n' "$(now_ms)" "$FEATURES" > "$beat_tmp" 2>/dev/null; then
    mv "$beat_tmp" "$UPDATE_DIR/updater.json" 2>/dev/null || true
  fi
  process_request || true
  sleep "$INTERVAL"
done
