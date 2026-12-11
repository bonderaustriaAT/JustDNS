#!/usr/bin/env bash
# Klon-Update des Updater-Sidecars ueber alle Installationsarten.
# Used by .github/workflows/updater-test.yml.
#
# Usage: scripts/updater-clone-test.sh <mode> [args]
#   prepare <src-image> <from> <to>
#                  lokale Registry localhost:5000 mit justdns:<from>/<to>,
#                  kaputtem justdns:v99.0.0, Sidecar :pr und Sidecar-Variante :<to>
#   otherproject   compose mit anderem Projektnamen, relativem Bind-Mount, Bridge
#   dockerrun      docker run ohne Volumes (anonyme Volumes), Daten bleiben
#   macvlan        docker run auf macvlan mit dynamischer IP: IP und MAC bleiben
#   rollback       wie macvlan, Ziel kaputt: Rollback, IP und MAC bleiben
#   selfupdate     Sidecar hebt sich nach dem Update selbst auf <to>
#   upstream       Ziel gesund, aber ohne Upstream (alter mit): Rollback
#   precheck       check-request.json: ok fuer <to>, Problem fuer fehlendes Image (v98.0.0, nie anlegen)
#   cluster <src-image> <from>
#                  echtes Cluster-Update: Node A compose/Bridge, Node B docker run
#                  auf macvlan mit dynamischer IP, Sidecar aus diesem Stand
#   cleanup        alles entfernen
# Env: FROM, TO (Tags), UPD (Sidecar-Image, Vorgabe localhost:5000/justdns-updater:pr)
set -euo pipefail
trap 'echo "FAIL: line $LINENO" >&2; dump' ERR

MODE="${1:?mode}"
shift || true
REG=localhost:5000
IMAGE="$REG/justdns"
UPD="${UPD:-$REG/justdns-updater:pr}"
FROM="${FROM:-}"
TO="${TO:-}"
DIR="${RUNNER_TEMP:-/tmp}/justdns-uct"
NET=jdlan
SUBNET=10.77.0
PASS="clone-test-pass-1"
KEY="clone-test-sync-key-0123456789"

die() { echo "FAIL: $*" >&2; dump; exit 1; }

dump() {
  docker ps -a --format '{{.Names}}\t{{.Image}}\t{{.Status}}' >&2 || true
  for c in $(docker ps -a --format '{{.Names}}' | grep -E 'updater' || true); do
    echo "--- logs $c" >&2
    docker logs "$c" 2>&1 | tail -n 80 >&2 || true
  done
  for c in justdns JustDNS nodea nodeb; do
    docker inspect "$c" >/dev/null 2>&1 || continue
    echo "--- logs $c" >&2
    docker logs "$c" 2>&1 | tail -n 30 >&2 || true
  done
}

cleanup() {
  ids=$(docker ps -aq --filter label=jd.test=1 2>/dev/null || true)
  [ -n "$ids" ] && docker rm -f $ids >/dev/null 2>&1 || true
  for c in justdns JustDNS justdns-updater justdns-update-old justdns-update-new \
    justdns-updater-update-new nodea nodeb nodeb-updater nodea-updater filler; do
    docker rm -f "$c" >/dev/null 2>&1 || true
  done
  for p in mystack justdns nodea; do
    docker compose -p "$p" down -v --remove-orphans >/dev/null 2>&1 || true
  done
  docker volume ls -q | grep -E '^(uct-|nodeb-|justdns-data|justdns-keys)' | xargs -r docker volume rm -f >/dev/null 2>&1 || true
  docker network rm "$NET" >/dev/null 2>&1 || true
  sudo ip link del jd-shim >/dev/null 2>&1 || true
  sudo ip link del jd-dummy0 >/dev/null 2>&1 || true
  sudo rm -rf "$DIR"
}

# --- Helfer ----------------------------------------------------------------------

wait_healthy() {
  for _ in $(seq 1 60); do
    st=$(docker inspect -f '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{end}}' "$1" 2>/dev/null || echo missing)
    [ "$st" = "running healthy" ] && return 0
    sleep 3
  done
  die "$1 not healthy ($st)"
}

# Auftrag an den Sidecar: request <updater> <version>
request() {
  docker exec "$1" sh -c "printf '{\"version\":\"$2\"}' > /data/update/request.json.tmp && mv /data/update/request.json.tmp /data/update/request.json"
}

# Endphase des Sidecars: final_status <updater>  -> JSON
final_status() {
  status=""
  for _ in $(seq 1 120); do
    status=$(docker exec "$1" cat /data/update/status.json 2>/dev/null || true)
    phase=$(printf '%s' "$status" | jq -r '.phase // empty' 2>/dev/null || true)
    case "$phase" in
      done|failed|rolled_back) break ;;
    esac
    sleep 3
  done
  printf '%s\n' "$status"
}

wait_beat() {
  for _ in $(seq 1 30); do
    if docker exec "$1" cat /data/update/updater.json 2>/dev/null | jq -e '.features | index("clone")' >/dev/null 2>&1; then
      return 0
    fi
    sleep 2
  done
  die "$1 has no heartbeat with the clone feature"
}

image_of() { docker inspect -f '{{.Config.Image}}' "$1"; }
ip_of() { docker inspect -f "{{with index .NetworkSettings.Networks \"$NET\"}}{{.IPAddress}}{{end}}" "$1"; }
mac_of() { docker inspect -f "{{with index .NetworkSettings.Networks \"$NET\"}}{{.MacAddress}}{{end}}" "$1"; }

# Sidecar loescht den alten Container erst nach seiner eigenen Gesundheitspruefung.
no_leftovers() {
  for _ in $(seq 1 30); do
    left=$(docker ps -a --format '{{.Names}}' | grep -E -- '-update-(old|new)$' || true)
    [ -z "$left" ] && return 0
    sleep 3
  done
  die "leftover containers: $left"
}

macvlan_net() {
  sudo ip link add jd-dummy0 type dummy
  sudo ip link set jd-dummy0 up
  docker network create -d macvlan --subnet "$SUBNET.0/24" --gateway "$SUBNET.1" \
    -o parent=jd-dummy0 "$NET" >/dev/null
  # Host-Zugang ins macvlan (Host und Bridge-Container erreichen die Node).
  sudo ip link add jd-shim link jd-dummy0 type macvlan mode bridge
  sudo ip addr add "$SUBNET.254/32" dev jd-shim
  sudo ip link set jd-shim up
  sudo ip route add "$SUBNET.0/24" dev jd-shim
}

# Allocator weiterschieben, damit ein naives Neuerstellen eine andere IP bekaeme.
shift_allocator() {
  docker run -d --name filler --label jd.test=1 --network "$NET" busybox sleep 600 >/dev/null
  docker rm -f filler >/dev/null
}

# API-Aufruf mit Cookie-Jar: call <base> <jar> <method> <path> [json]
call() {
  local base="$1" jar="$2" method="$3" path="$4" body="${5:-}" code
  local args=(-sS -o "$DIR/body.json" -w '%{http_code}' -X "$method" -b "$jar" -c "$jar"
    -H 'content-type: application/json' --max-time 30)
  [ -n "$body" ] && args+=(--data "$body")
  code=$(curl "${args[@]}" "$base$path" 2>/dev/null) || code=000
  if [ "${code:0:1}" != 2 ]; then
    echo "$method $path -> $code $(head -c 300 "$DIR/body.json" 2>/dev/null)" >&2
    return 1
  fi
}

setup_login() {
  local base="$1" jar="$2"
  for _ in $(seq 1 60); do
    curl -fsS --max-time 5 "$base/api/health" >/dev/null 2>&1 && break
    sleep 2
  done
  call "$base" "$jar" POST /api/auth/setup "$(jq -nc --arg p "$PASS" '{username:"admin",password:$p}')" || true
  login "$base" "$jar"
}

login() {
  rm -f "$2"
  call "$1" "$2" POST /api/auth/login "$(jq -nc --arg p "$PASS" '{username:"admin",password:$p}')"
}

# --- Modi --------------------------------------------------------------------------

case "$MODE" in
  prepare)
    src="${1:?src image}"
    FROM="${2:?from}"
    TO="${3:?to}"
    docker run -d --name jdreg --restart always -p 5000:5000 registry:2 >/dev/null
    for _ in $(seq 1 20); do curl -fs http://localhost:5000/v2/ >/dev/null && break; sleep 1; done
    for t in "$FROM" "$TO"; do
      # Einzel-Plattform neu bauen: Push eines halb geladenen Multi-Arch-Index scheitert.
      # ghcr bricht gelegentlich ab (EOF): wiederholen.
      for try in 1 2 3 4; do
        docker pull -q --platform linux/amd64 "$src:$t" >/dev/null && break
        [ "$try" = 4 ] && die "pull $src:$t failed"
        sleep $((try * 5))
      done
      printf 'FROM %s\n' "$src:$t" | docker build -q --platform linux/amd64 -t "$IMAGE:$t" - >/dev/null
      docker push -q "$IMAGE:$t" >/dev/null
    done
    # Kaputtes Ziel: startet, wird nie gesund.
    printf 'FROM %s\nHEALTHCHECK --interval=3s --timeout=2s --start-period=1s --retries=2 CMD false\n' "$IMAGE:$TO" |
      docker build -q -t "$IMAGE:v99.0.0" - >/dev/null
    docker push -q "$IMAGE:v99.0.0" >/dev/null
    # Upstream-Vergleich: v96 meldet Upstream ok, v97 gesund aber Upstream fail.
    for pair in v96.0.0:ok v97.0.0:fail; do
      tag="${pair%%:*}"
      up="${pair#*:}"
      cat <<EOF | docker build -q -t "$IMAGE:$tag" - >/dev/null
FROM $IMAGE:$TO
HEALTHCHECK --interval=3s --timeout=2s --start-period=1s --retries=2 \
  CMD curl -fs http://localhost:8080/api/health >/dev/null && echo '{"status":"ok","upstream":"$up"}'
EOF
      docker push -q "$IMAGE:$tag" >/dev/null
    done
    docker build -q -t "$REG/justdns-updater:pr" deploy/updater >/dev/null
    docker push -q "$REG/justdns-updater:pr" >/dev/null
    # Variante mit anderer Image-ID fuer das Selbstupdate.
    docker build -q --label at.justdns.test.variant=2 --build-arg APP_VERSION="$TO" \
      -t "$REG/justdns-updater:$TO" deploy/updater >/dev/null
    docker push -q "$REG/justdns-updater:$TO" >/dev/null
    echo "registry ready: $FROM $TO v96.0.0 v97.0.0 v99.0.0, updater :pr and :$TO"
    exit 0
    ;;

  otherproject)
    cleanup
    mkdir -p "$DIR/stack/conf"
    echo hello > "$DIR/stack/conf/hello.txt"
    printf 'JUSTDNS_TAG=%s\n' "$FROM" > "$DIR/stack/.env"
    cat > "$DIR/stack/docker-compose.yml" <<EOF
services:
  justdns:
    image: $IMAGE:\${JUSTDNS_TAG}
    container_name: justdns
    ports:
      - "127.0.0.1:18080:8080/tcp"
    volumes:
      - uct-data:/data
      - uct-keys:/keys
      - ./conf:/conf:ro
    environment:
      JUSTDNS_DATA_DIR: /data
      JUSTDNS_SECRET_KEY_PATH: /keys/master.key
      JUSTDNS_DNSSEC: "true"
  updater:
    image: $UPD
    container_name: justdns-updater
    environment:
      JUSTDNS_IMAGE: $IMAGE
      JUSTDNS_SERVICE: justdns
      JUSTDNS_UPDATE_POLL: "3"
      JUSTDNS_UPDATER_SELFUPDATE: "0"
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - uct-data:/data
      - ./:/project
volumes:
  uct-data:
  uct-keys:
EOF
    (cd "$DIR/stack" && docker compose -p mystack up -d)
    wait_healthy justdns
    wait_beat justdns-updater
    request justdns-updater "$TO"
    status=$(final_status justdns-updater)
    echo "status: $status"
    [ "$(printf '%s' "$status" | jq -r .phase)" = done ] || die "update not done"
    wait_healthy justdns
    [ "$(image_of justdns)" = "$IMAGE:$TO" ] || die "image $(image_of justdns)"
    src=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/conf"}}{{.Source}}{{end}}{{end}}' justdns)
    [ "$src" = "$DIR/stack/conf" ] || die "bind source $src"
    docker exec justdns cat /conf/hello.txt | grep -q hello || die "bind mount content"
    cid=$(docker inspect -f '{{.Id}}' justdns)
    [ "$(cd "$DIR/stack" && docker compose -p mystack ps -q justdns)" = "$cid" ] || die "compose lost the container"
    grep -qx "JUSTDNS_TAG=$TO" "$DIR/stack/.env" || die ".env not updated"
    no_leftovers
    # Spaeteres compose up bleibt auf der neuen Version.
    (cd "$DIR/stack" && docker compose -p mystack up -d)
    wait_healthy justdns
    [ "$(image_of justdns)" = "$IMAGE:$TO" ] || die "compose up changed the image"
    ;;

  dockerrun)
    cleanup
    mkdir -p "$DIR"
    # Fest gespeicherte, veraltete APP_VERSION (wie von NAS-Oberflaechen).
    docker run -d --name justdns -p 127.0.0.1:18080:8080 \
      -e JUSTDNS_DATA_DIR=/data -e JUSTDNS_SECRET_KEY_PATH=/keys/master.key \
      -e APP_VERSION=v0.0.1-rc1 \
      "$IMAGE:$FROM" >/dev/null
    wait_healthy justdns
    setup_login http://127.0.0.1:18080 "$DIR/jar"
    vol_before=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/data"}}{{.Name}}{{end}}{{end}}' justdns)
    docker run -d --name justdns-updater --label jd.test=1 \
      -v /var/run/docker.sock:/var/run/docker.sock --volumes-from justdns \
      -e JUSTDNS_IMAGE="$IMAGE" -e JUSTDNS_UPDATE_POLL=3 -e JUSTDNS_UPDATER_SELFUPDATE=0 "$UPD" >/dev/null
    wait_beat justdns-updater
    request justdns-updater "$TO"
    status=$(final_status justdns-updater)
    echo "status: $status"
    [ "$(printf '%s' "$status" | jq -r .phase)" = done ] || die "update not done"
    wait_healthy justdns
    [ "$(image_of justdns)" = "$IMAGE:$TO" ] || die "image $(image_of justdns)"
    vol_after=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/data"}}{{.Name}}{{end}}{{end}}' justdns)
    [ "$vol_before" = "$vol_after" ] || die "data volume changed $vol_before -> $vol_after"
    [ "$(docker inspect -f '{{.HostConfig.PortBindings}}' justdns)" != "map[]" ] || die "port binding lost"
    login http://127.0.0.1:18080 "$DIR/jar" || die "login after update failed, data lost"
    docker inspect -f '{{range .Config.Env}}{{println .}}{{end}}' justdns | grep -q '^APP_VERSION=v0.0.1-rc1$' &&
      die "stale APP_VERSION carried over"
    no_leftovers
    ;;

  upstream)
    # Alter erreicht Upstreams, neuer nicht (trotz healthy): Rollback.
    cleanup
    mkdir -p "$DIR"
    docker run -d --name justdns -p 127.0.0.1:18080:8080 \
      -v uct-data:/data -v uct-keys:/keys \
      -e JUSTDNS_DATA_DIR=/data -e JUSTDNS_SECRET_KEY_PATH=/keys/master.key \
      "$IMAGE:v96.0.0" >/dev/null
    wait_healthy justdns
    docker inspect -f '{{json .State.Health.Log}}' justdns | jq -e 'map(.Output | fromjson? | objects | .upstream) | index("ok")' >/dev/null ||
      die "v96 health log has no upstream ok: $(docker inspect -f '{{json .State.Health.Log}}' justdns)"
    docker run -d --name justdns-updater --label jd.test=1 \
      -v /var/run/docker.sock:/var/run/docker.sock -v uct-data:/data \
      -e JUSTDNS_IMAGE="$IMAGE" -e JUSTDNS_UPDATE_POLL=3 -e JUSTDNS_UPDATER_SELFUPDATE=0 \
      -e JUSTDNS_UPDATE_HEALTH_TIMEOUT=60 -e JUSTDNS_UPDATE_UPSTREAM_TIMEOUT=60 "$UPD" >/dev/null
    wait_beat justdns-updater
    request justdns-updater v97.0.0
    status=$(final_status justdns-updater)
    echo "status: $status"
    [ "$(printf '%s' "$status" | jq -r .phase)" = rolled_back ] || die "phase is not rolled_back"
    printf '%s' "$status" | grep -q "upstreams" || die "rollback reason is not the upstream check"
    wait_healthy justdns
    [ "$(image_of justdns)" = "$IMAGE:v96.0.0" ] || die "not back on v96.0.0: $(image_of justdns)"
    no_leftovers
    ;;

  macvlan|rollback)
    cleanup
    mkdir -p "$DIR"
    macvlan_net
    docker run -d --name justdns --network "$NET" \
      -v uct-data:/data -v uct-keys:/keys \
      -e JUSTDNS_DATA_DIR=/data -e JUSTDNS_SECRET_KEY_PATH=/keys/master.key \
      "$IMAGE:$FROM" >/dev/null
    wait_healthy justdns
    shift_allocator
    ip_before=$(ip_of justdns)
    mac_before=$(mac_of justdns)
    [ -n "$ip_before" ] || die "no macvlan address"
    docker run -d --name justdns-updater --label jd.test=1 \
      -v /var/run/docker.sock:/var/run/docker.sock -v uct-data:/data \
      -e JUSTDNS_IMAGE="$IMAGE" -e JUSTDNS_UPDATE_POLL=3 -e JUSTDNS_UPDATER_SELFUPDATE=0 \
      -e JUSTDNS_UPDATE_HEALTH_TIMEOUT=60 "$UPD" >/dev/null
    wait_beat justdns-updater
    target="$TO"
    want=done
    if [ "$MODE" = rollback ]; then
      target=v99.0.0
      want=rolled_back
    fi
    request justdns-updater "$target"
    status=$(final_status justdns-updater)
    echo "status: $status"
    [ "$(printf '%s' "$status" | jq -r .phase)" = "$want" ] || die "phase is not $want"
    wait_healthy justdns
    if [ "$MODE" = rollback ]; then
      [ "$(image_of justdns)" = "$IMAGE:$FROM" ] || die "not back on $FROM: $(image_of justdns)"
    else
      [ "$(image_of justdns)" = "$IMAGE:$TO" ] || die "image $(image_of justdns)"
    fi
    echo "address $ip_before/$mac_before -> $(ip_of justdns)/$(mac_of justdns)"
    [ "$(ip_of justdns)" = "$ip_before" ] || die "address changed"
    [ "$(mac_of justdns)" = "$mac_before" ] || die "MAC changed"
    curl -fsS --max-time 5 "http://$ip_before:8080/api/health" >/dev/null || die "not reachable at $ip_before"
    no_leftovers
    ;;

  selfupdate)
    cleanup
    mkdir -p "$DIR/official"
    cat > "$DIR/official/.env" <<EOF
JUSTDNS_TAG=$FROM
JUSTDNS_UPDATER_TAG=pr
EOF
    cat > "$DIR/official/docker-compose.yml" <<EOF
name: justdns
services:
  justdns:
    image: $IMAGE:\${JUSTDNS_TAG}
    container_name: justdns
    ports:
      - "127.0.0.1:18080:8080/tcp"
    volumes:
      - justdns-data:/data
      - justdns-keys:/keys
  updater:
    image: $REG/justdns-updater:\${JUSTDNS_UPDATER_TAG}
    container_name: justdns-updater
    environment:
      JUSTDNS_IMAGE: $IMAGE
      JUSTDNS_SERVICE: justdns
      JUSTDNS_COMPOSE_FILE: /project/docker-compose.yml
      JUSTDNS_ENV_FILE: /project/.env
      JUSTDNS_UPDATE_POLL: "3"
      COMPOSE_PROJECT_NAME: justdns
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - justdns-data:/data
      - ./:/project
volumes:
  justdns-data:
    name: justdns-data
  justdns-keys:
    name: justdns-keys
EOF
    (cd "$DIR/official" && docker compose up -d)
    wait_healthy justdns
    wait_beat justdns-updater
    request justdns-updater "$TO"
    status=$(final_status justdns-updater)
    echo "status: $status"
    [ "$(printf '%s' "$status" | jq -r .phase)" = done ] || die "update not done"
    # Neuer Sidecar uebernimmt: genau einer, Name gleich, Image :<to>.
    ok=0
    for _ in $(seq 1 60); do
      names=$(docker ps -a --format '{{.Names}}' | grep -c '^justdns-updater' || true)
      if [ "$names" = 1 ] && [ "$(image_of justdns-updater 2>/dev/null)" = "$REG/justdns-updater:$TO" ] &&
        [ "$(docker inspect -f '{{.State.Running}}' justdns-updater)" = true ]; then
        ok=1
        break
      fi
      sleep 3
    done
    [ "$ok" = 1 ] || die "updater did not take over"
    wait_beat justdns-updater
    # Nichts fest in .env.
    grep -qx "JUSTDNS_UPDATER_TAG=pr" "$DIR/official/.env" || die ".env updater tag changed: $(cat "$DIR/official/.env")"
    # Updater zuerst: nur die Ausgabe des neuen Containers kennt den Lauf.
    docker logs justdns-updater 2>&1 | grep -q "taking over from the previous updater" ||
      die "the new updater did not take over"
    docker logs justdns-updater 2>&1 | grep -q "phase done ($TO)" ||
      die "the update was not run by the new updater"
    [ "$(cd "$DIR/official" && docker compose ps -q updater)" = "$(docker inspect -f '{{.Id}}' justdns-updater)" ] ||
      die "compose lost the updater"
    [ "$(image_of justdns)" = "$IMAGE:$TO" ] || die "image $(image_of justdns)"
    no_leftovers
    ;;

  idlesync)
    # JustDNS laeuft, dann von Hand auf $TO: der Updater muss von selbst nachziehen.
    cleanup
    mkdir -p "$DIR"
    docker run -d --name justdns -v uct-data:/data -v uct-keys:/keys \
      -e JUSTDNS_DATA_DIR=/data -e JUSTDNS_SECRET_KEY_PATH=/keys/master.key "$IMAGE:$FROM" >/dev/null
    docker run -d --name justdns-updater --label jd.test=1 \
      -v /var/run/docker.sock:/var/run/docker.sock -v uct-data:/data \
      -e JUSTDNS_IMAGE="$IMAGE" -e JUSTDNS_UPDATE_POLL=3 -e JUSTDNS_UPDATER_SYNC_SECS=10 \
      "$REG/justdns-updater:pr" >/dev/null
    wait_healthy justdns
    wait_beat justdns-updater
    # Erster Lauf ($FROM-Updater fehlt in der Registry): bleibt :pr.
    sleep 15
    [ "$(image_of justdns-updater)" = "$REG/justdns-updater:pr" ] || die "updater moved early: $(image_of justdns-updater)"
    docker rm -f justdns >/dev/null
    docker run -d --name justdns -v uct-data:/data -v uct-keys:/keys \
      -e JUSTDNS_DATA_DIR=/data -e JUSTDNS_SECRET_KEY_PATH=/keys/master.key "$IMAGE:$TO" >/dev/null
    ok=0
    for _ in $(seq 1 60); do
      if [ "$(image_of justdns-updater 2>/dev/null)" = "$REG/justdns-updater:$TO" ] &&
        [ "$(docker inspect -f '{{.State.Running}}' justdns-updater 2>/dev/null)" = true ]; then
        ok=1
        break
      fi
      sleep 3
    done
    [ "$ok" = 1 ] || die "updater did not catch up with JustDNS"
    wait_beat justdns-updater
    [ "$(docker ps -a --format '{{.Names}}' | grep -c '^justdns-updater')" = 1 ] || die "more than one updater"
    [ "$(image_of justdns)" = "$IMAGE:$TO" ] || die "JustDNS changed: $(image_of justdns)"
    no_leftovers
    ;;

  precheck)
    cleanup
    mkdir -p "$DIR"
    docker run -d --name justdns -v uct-data:/data -v uct-keys:/keys \
      -e JUSTDNS_DATA_DIR=/data -e JUSTDNS_SECRET_KEY_PATH=/keys/master.key "$IMAGE:$FROM" >/dev/null
    # Host-Netz: die Registry-Pruefung (docker manifest) laeuft im Sidecar selbst.
    docker run -d --name justdns-updater --label jd.test=1 --network host \
      -v /var/run/docker.sock:/var/run/docker.sock -v uct-data:/data \
      -e JUSTDNS_IMAGE="$IMAGE" -e JUSTDNS_UPDATE_POLL=3 "$UPD" >/dev/null
    wait_beat justdns-updater
    for case in "t1 $TO true" "t2 v98.0.0 false"; do
      set -- $case
      docker exec justdns-updater sh -c "printf '{\"version\":\"$2\",\"token\":\"$1\"}' > /data/update/check-request.json"
      res=""
      for _ in $(seq 1 40); do
        res=$(docker exec justdns-updater cat /data/update/check.json 2>/dev/null || true)
        [ "$(printf '%s' "$res" | jq -r '.token // empty' 2>/dev/null)" = "$1" ] && break
        sleep 2
      done
      echo "check $2: $res"
      [ "$(printf '%s' "$res" | jq -r .ok)" = "$3" ] || die "check $2 ok != $3"
      [ "$(printf '%s' "$res" | jq -r .container)" = justdns ] || die "check container"
    done
    printf '%s' "$res" | jq -e '.problems | any(test("not found in the registry"))' >/dev/null || die "missing image not reported"
    ;;

  cluster)
    src="${1:?src image}"
    FROM="${2:?from}"
    cleanup
    mkdir -p "$DIR/nodea/conf"
    macvlan_net
    # Registry-Container ins macvlan haengen, damit macvlan-Nodes ihn erreichen.
    REG_IP="$SUBNET.250"
    docker network connect --ip "$REG_IP" "$NET" jdreg 2>/dev/null || true
    # Bridge-Gateway = Host-IP aus Sicht der Bridge-Container.
    BRIDGE_GW=$(docker network inspect bridge --format '{{(index .IPAM.Config 0).Gateway}}')
    REG_BRIDGE="$BRIDGE_GW:5000"
    REG_MACVLAN="$REG_IP:5000"
    # Node B: docker run, macvlan, dynamische IP, Sidecar per docker run.
    docker run -d --name nodeb --network "$NET" \
      -v nodeb-data:/data -v nodeb-keys:/keys \
      -e JUSTDNS_DATA_DIR=/data -e JUSTDNS_SECRET_KEY_PATH=/keys/master.key \
      -e JUSTDNS_SYNC_KEY="$KEY" -e JUSTDNS_UPDATE_CHANNEL=beta \
      -e JUSTDNS_GITHUB_TOKEN="${GH_TOKEN:-}" \
      -e JUSTDNS_UPDATE_IMAGE="$REG_MACVLAN/justdns" \
      "$IMAGE:$FROM" >/dev/null
    wait_healthy nodeb
    shift_allocator
    bip=$(ip_of nodeb)
    bmac=$(mac_of nodeb)
    docker run -d --name nodeb-updater --label jd.test=1 \
      -v /var/run/docker.sock:/var/run/docker.sock -v nodeb-data:/data \
      -e JUSTDNS_IMAGE="$REG_BRIDGE/justdns" -e JUSTDNS_SERVICE=nodeb -e JUSTDNS_UPDATE_POLL=3 \
      -e JUSTDNS_UPDATER_SELFUPDATE=0 "$UPD" >/dev/null
    # Node A: compose, eigener Projektname, Bridge, relativer Bind-Mount.
    cat > "$DIR/nodea/docker-compose.yml" <<EOF
services:
  justdns:
    image: $IMAGE:\${JUSTDNS_TAG}
    container_name: nodea
    ports:
      - "18080:8080/tcp"
    volumes:
      - nodea-data:/data
      - nodea-keys:/keys
      - ./conf:/conf:ro
    environment:
      JUSTDNS_DATA_DIR: /data
      JUSTDNS_SECRET_KEY_PATH: /keys/master.key
      JUSTDNS_SYNC_KEY: "$KEY"
      JUSTDNS_UPDATE_CHANNEL: beta
      JUSTDNS_UPDATE_IMAGE: "$REG_BRIDGE/justdns"
      # Runner teilen sich IPs: mit Token kein GitHub-Limit (ab Version mit Token-Support).
      JUSTDNS_GITHUB_TOKEN: "\${GH_TOKEN:-}"
  updater:
    image: $UPD
    container_name: nodea-updater
    environment:
      JUSTDNS_IMAGE: "$REG_BRIDGE/justdns"
      JUSTDNS_SERVICE: justdns
      JUSTDNS_UPDATE_POLL: "3"
      # Sonst uebernimmt der veroeffentlichte Updater und der PR-Stand bleibt ungetestet.
      JUSTDNS_UPDATER_SELFUPDATE: "0"
    volumes:
      - /var/run/docker.sock:/var/run/docker.sock
      - nodea-data:/data
      - ./:/project
volumes:
  nodea-data:
  nodea-keys:
EOF
    printf 'JUSTDNS_TAG=%s\n' "$FROM" > "$DIR/nodea/.env"
    (cd "$DIR/nodea" && docker compose -p nodea up -d)
    wait_healthy nodea
    wait_beat nodea-updater
    wait_beat nodeb-updater
    A=http://127.0.0.1:18080
    B="http://$bip:8080"
    A_URL="http://$SUBNET.254:18080"
    setup_login "$A" "$DIR/jara"
    setup_login "$B" "$DIR/jarb"
    call "$A" "$DIR/jara" POST /api/ha/enable '{"enabled":true}'
    call "$A" "$DIR/jara" PUT /api/ha/address "$(jq -nc --arg u "$A_URL" '{url:$u}')"
    call "$B" "$DIR/jarb" POST /api/ha/enable '{"enabled":true}'
    call "$B" "$DIR/jarb" PUT /api/ha/address "$(jq -nc --arg u "$B" '{url:$u}')"
    call "$A" "$DIR/jara" POST /api/ha/peers "$(jq -nc --arg u "$B" '{url:$u}')"
    call "$A" "$DIR/jara" GET /api/ha/status
    a_id=$(jq -r .nodeId "$DIR/body.json")
    call "$A" "$DIR/jara" POST /api/ha/primary "$(jq -nc --arg n "$a_id" '{nodeId:$n}')"
    # Wirklich verbunden: A hat mit B synchronisiert.
    joined='[.peers[]? | select((.peerNodeId // "") != "" and (.lastSyncMs // null) != null)] | length > 0'
    for _ in $(seq 1 40); do
      call "$A" "$DIR/jara" GET /api/ha/status >/dev/null 2>&1 &&
        jq -e "$joined" "$DIR/body.json" >/dev/null && break
      sleep 3
    done
    jq -e "$joined" "$DIR/body.json" >/dev/null || die "B never joined: $(cat "$DIR/body.json")"
    call "$A" "$DIR/jara" POST /api/update/check || true
    for _ in $(seq 1 20); do
      call "$A" "$DIR/jara" GET /api/update && jq -e '.updateAvailable == true' "$DIR/body.json" >/dev/null && break
      sleep 3
    done
    TO=$(jq -r '.latestVersion // empty' "$DIR/body.json")
    jq -e '.updateAvailable == true' "$DIR/body.json" >/dev/null || die "no update offered on A: $(cat "$DIR/body.json")"
    echo "cluster update $FROM -> $TO, node B at $bip ($bmac)"
    call "$A" "$DIR/jara" POST /api/ha/cluster-update '{"password":""}'
    # B zuerst, dann A selbst. A startet neu: Fehler beim Abfragen sind normal.
    b_done=0
    for _ in $(seq 1 200); do
      if call "$A" "$DIR/jara" GET /api/ha/cluster-update >/dev/null 2>&1; then
        phase=$(jq -r .phase "$DIR/body.json")
        if [ "$phase" = aborted ]; then
          jq . "$DIR/body.json" >&2
          die "cluster update aborted"
        fi
      else
        login "$A" "$DIR/jara" >/dev/null 2>&1 || true
      fi
      [ "$(image_of nodeb 2>/dev/null)" = "$src:$TO" ] && b_done=1
      if [ "$b_done" = 1 ] && [ "$(image_of nodea 2>/dev/null)" = "$src:$TO" ] &&
        [ "$(docker inspect -f '{{.State.Health.Status}}' nodea 2>/dev/null)" = healthy ]; then
        break
      fi
      sleep 5
    done
    if [ "$(image_of nodea)" != "$src:$TO" ]; then
      call "$A" "$DIR/jara" GET /api/ha/cluster-update >/dev/null 2>&1 && jq . "$DIR/body.json" >&2 || true
    fi
    [ "$(image_of nodeb)" = "$src:$TO" ] || die "node B not on $TO"
    [ "$(image_of nodea)" = "$src:$TO" ] || die "node A not on $TO"
    wait_healthy nodeb
    wait_healthy nodea
    echo "node B $bip/$bmac -> $(ip_of nodeb)/$(mac_of nodeb)"
    [ "$(ip_of nodeb)" = "$bip" ] || die "node B address changed"
    [ "$(mac_of nodeb)" = "$bmac" ] || die "node B MAC changed"
    src_bind=$(docker inspect -f '{{range .Mounts}}{{if eq .Destination "/conf"}}{{.Source}}{{end}}{{end}}' nodea)
    [ "$src_bind" = "$DIR/nodea/conf" ] || die "node A bind source $src_bind"
    login "$A" "$DIR/jara"
    synced=0
    for _ in $(seq 1 20); do
      call "$A" "$DIR/jara" GET /api/ha/status >/dev/null 2>&1 &&
        jq -e "$joined" "$DIR/body.json" >/dev/null && { synced=1; break; }
      sleep 3
    done
    [ "$synced" = 1 ] || die "cluster lost B: $(cat "$DIR/body.json")"
    no_leftovers
    ;;

  cleanup)
    cleanup
    ;;
  *)
    die "unknown mode $MODE"
    ;;
esac
echo "ok: $MODE"
