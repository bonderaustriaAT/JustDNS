#!/usr/bin/env bash
# One-click update through the real updater sidecar on special networks.
# Used by .github/workflows/upgrade-test.yml.
# Usage: scripts/updater-net-test.sh <mode> <image> <from> <to>  (UPD: Sidecar-Image, Vorgabe <image>-updater:<to>)
#   macvlan   service only on a macvlan network (dummy parent): no port
#             override, update done, address unchanged
#   busy80    bridge, host port 80 taken: start fails, retry without 80
#             succeeds, 443 und 9443 bleiben veroeffentlicht, nur 80 abgelehnt
#   cleanup   remove everything
set -euo pipefail
trap 'echo "FAIL: line $LINENO" >&2; dump' ERR

MODE="${1:?mode}"
IMAGE="${2:-}"
FROM="${3:-}"
TO="${4:-}"
DIR="${RUNNER_TEMP:-/tmp}/justdns-unt"
PROJECT=justdns
NET=jdlan

die() { echo "FAIL: $*" >&2; dump; exit 1; }

dump() {
  docker ps -a >&2 || true
  docker logs justdns-updater 2>&1 | tail -n 60 >&2 || true
  docker logs justdns 2>&1 | tail -n 30 >&2 || true
  [ -f "$DIR/docker-compose.override.yml" ] && cat "$DIR/docker-compose.override.yml" >&2 || true
  docker exec justdns-updater cat /data/update/status.json >&2 2>/dev/null || true
}

dc() { docker compose -p "$PROJECT" -f "$DIR/docker-compose.yml" --env-file "$DIR/.env" "$@"; }

cleanup() {
  [ -f "$DIR/docker-compose.yml" ] && dc down -v --remove-orphans >/dev/null 2>&1 || true
  docker rm -f justdns justdns-updater port80 >/dev/null 2>&1 || true
  docker network rm "$NET" >/dev/null 2>&1 || true
  sudo ip link del jd-dummy0 >/dev/null 2>&1 || true
  rm -rf "$DIR"
}

write_compose() {
  # $1: networks block of the justdns service, $2: top-level networks block
  mkdir -p "$DIR"
  printf 'JUSTDNS_TAG=%s\n' "$FROM" > "$DIR/.env"
  cat > "$DIR/docker-compose.yml" <<EOF
services:
  justdns:
    image: $IMAGE:\${JUSTDNS_TAG}
    container_name: justdns
    volumes:
      - justdns-data:/data
      - justdns-keys:/keys
    environment:
      JUSTDNS_DATA_DIR: /data
      JUSTDNS_SECRET_KEY_PATH: /keys/master.key
$1
  updater:
    image: ${UPD:-$IMAGE-updater:$TO}
    container_name: justdns-updater
    environment:
      JUSTDNS_IMAGE: $IMAGE
      JUSTDNS_SERVICE: justdns
      JUSTDNS_COMPOSE_FILE: /project/docker-compose.yml
      JUSTDNS_ENV_FILE: /project/.env
      JUSTDNS_DATA_DIR: /data
      JUSTDNS_UPDATE_POLL: "3"
      COMPOSE_PROJECT_NAME: $PROJECT
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - justdns-data:/data
      - $DIR:/project
volumes:
  justdns-data:
  justdns-keys:
$2
EOF
}

addr() {
  docker inspect --format "{{with index .NetworkSettings.Networks \"$NET\"}}{{.IPAddress}}{{end}}" justdns 2>/dev/null || true
}

# Updater without the netports feature: nothing to test.
needs_feature() {
  for _ in $(seq 1 20); do
    beat=$(docker exec justdns-updater cat /data/update/updater.json 2>/dev/null || true)
    [ -n "$beat" ] && break
    sleep 2
  done
  if ! printf '%s' "$beat" | jq -e '.features | index("netports")' >/dev/null 2>&1; then
    echo "skip: updater $TO has no netports feature"
    cleanup
    exit 0
  fi
}

run_update() {
  dc up -d
  needs_feature
  # Old version healthy first.
  for _ in $(seq 1 40); do
    [ "$(docker inspect -f '{{.State.Health.Status}}' justdns 2>/dev/null)" = healthy ] && break
    sleep 3
  done
  [ "$(docker inspect -f '{{.State.Health.Status}}' justdns)" = healthy ] || die "old version not healthy"
  docker exec justdns-updater sh -c "printf '{\"version\":\"$TO\"}' > /data/update/request.json.tmp && mv /data/update/request.json.tmp /data/update/request.json"
  phase=""
  for _ in $(seq 1 120); do
    status=$(docker exec justdns-updater cat /data/update/status.json 2>/dev/null || true)
    phase=$(printf '%s' "$status" | jq -r '.phase // empty' 2>/dev/null || true)
    case "$phase" in
      done|failed|rolled_back) break ;;
    esac
    sleep 3
  done
  echo "status: $status"
  [ "$phase" = done ] || die "update ended in phase '${phase:-none}'"
  ref=$(docker inspect -f '{{.Config.Image}}' justdns)
  [ "$ref" = "$IMAGE:$TO" ] || die "running $ref, expected $IMAGE:$TO"
  # Updater with the log feature: its log must hold the run.
  if printf '%s' "$beat" | jq -e '.features | index("log")' >/dev/null 2>&1; then
    # Log wird mit dem naechsten Herzschlag nach /data/update gespiegelt.
    logged=0
    for _ in $(seq 1 15); do
      docker exec justdns-updater grep -q "phase done ($TO)" /data/update/updater.log 2>/dev/null && { logged=1; break; }
      sleep 2
    done
    [ "$logged" = 1 ] || die "updater.log misses the run to $TO"
  fi
}

case "$MODE" in
  macvlan)
    cleanup
    sudo ip link add jd-dummy0 type dummy
    sudo ip link set jd-dummy0 up
    docker network create -d macvlan --subnet 10.99.0.0/24 --gateway 10.99.0.1 -o parent=jd-dummy0 "$NET" >/dev/null
    write_compose "    networks:
      - $NET" "networks:
  $NET:
    external: true"
    docker pull -q "$IMAGE:$FROM" >/dev/null
    before=""
    dc up -d justdns
    before=$(addr)
    [ -n "$before" ] || die "no macvlan address"
    run_update
    after=$(addr)
    echo "address $before -> $after"
    [ "$before" = "$after" ] || die "address changed $before -> $after"
    [ ! -f "$DIR/docker-compose.override.yml" ] || die "port override written on macvlan"
    if docker exec justdns-updater test -s /data/update/ports-declined; then die "port declined on macvlan"; fi
    ;;
  busy80)
    cleanup
    docker run -d --name port80 -p 80:80 busybox httpd -f -p 80 >/dev/null
    write_compose "    ports:
      - \"127.0.0.1:18080:8080/tcp\"" ""
    docker pull -q "$IMAGE:$FROM" >/dev/null
    run_update
    # 80 ist belegt; im CI kann auch 443 belegt sein.
    declined=$(docker exec justdns-updater cat /data/update/ports-declined)
    echo "$declined" | grep -qx 80 || die "declined ports: ${declined:-(none)}, expected 80 in list"
    ports=$(docker inspect -f '{{json .HostConfig.PortBindings}}' justdns)
    case "$ports" in
      *'"80/tcp"'*) die "port 80 published although it is taken: $ports" ;;
    esac
    case "$ports" in
      *'"9443/tcp"'*) ;;
      *) die "dashboard port 9443 missing: $ports" ;;
    esac
    if ! echo "$declined" | grep -qx 443; then
      case "$ports" in
        *'"443/tcp"'*) ;;
        *) die "port 443 missing (and not declined): $ports" ;;
      esac
    fi
    ov="$DIR/docker-compose.override.yml"
    [ -f "$ov" ] || die "override missing"
    if ! echo "$declined" | grep -qx 443; then
      grep -q '443:443/tcp' "$ov" || die "443 missing in the override"
    fi
    grep -q '9443:9443/tcp' "$ov" || die "9443 missing in the override"
    ! grep -qE '(^|[^0-9])80:80/tcp' "$ov" || die "80 written into the override although it is taken"
    ;;
  cleanup)
    cleanup
    ;;
  *)
    die "unknown mode $MODE"
    ;;
esac
echo "ok: $MODE"
