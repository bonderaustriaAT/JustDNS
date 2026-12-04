#!/usr/bin/env bash
# Upgrade/rollback test against published images. Used by .github/workflows/upgrade-test.yml.
# Usage: scripts/upgrade-test.sh <command> [args]
#   resolve-from <to>     previous stable tag below <to>
#   start <image>         run container on justdns-data + justdns-keys
#   wait                  wait for /api/health
#   setup                 create first admin
#   login                 login, expects status authenticated
#   seed                  add rewrite + device, store nodeId
#   verify                assert rewrite, device, nodeId
#   check-logs            fail on panicked/refusing
#   format-marker <image> print /data/.justdns-format if present
#   logs                  dump container logs
#   stop                  stop + remove container
set -euo pipefail

NAME="${UT_CONTAINER:-justdns-ut}"
BASE="${UT_BASE:-http://127.0.0.1:8080}"
WORK="${UT_WORK:-${RUNNER_TEMP:-/tmp}/justdns-ut}"
USER_NAME="${UT_USER:-admin}"
USER_PASS="${UT_PASS:-upgrade-test-pass-1}"
REWRITE_NAME="upgrade-test.home"
REWRITE_IP="192.168.77.7"
DEVICE_TARGET="192.168.77.8"
DEVICE_NAME="upgrade-test-device"

JAR="$WORK/cookies.txt"

die() { echo "FAIL: $*" >&2; exit 1; }

api() {
  # api <method> <path> [json]
  local method="$1" path="$2" body="${3:-}"
  local args=(-sS -o "$WORK/body.json" -w '%{http_code}' -X "$method"
    -b "$JAR" -c "$JAR" -H 'content-type: application/json')
  [ -n "$body" ] && args+=(--data "$body")
  local code
  mkdir -p "$WORK"
  code=$(curl "${args[@]}" "$BASE$path")
  if [ "${code:0:1}" != "2" ]; then
    echo "$method $path -> HTTP $code" >&2
    cat "$WORK/body.json" >&2 || true
    echo >&2
    return 1
  fi
}

cmd="${1:-}"
shift || true
case "$cmd" in
  resolve-from)
    to="${1:?to tag}"
    tags=$(git tag --sort=-v:refname | grep -v -- '-' || true)
    for t in $tags; do
      [ "$t" = "$to" ] && continue
      if [ "$(printf '%s\n%s\n' "$t" "$to" | sort -V | tail -n1)" = "$to" ]; then
        echo "$t"
        exit 0
      fi
    done
    die "no stable tag below $to"
    ;;
  start)
    image="${1:?image}"
    docker run -d --name "$NAME" \
      -p 127.0.0.1:8080:8080 \
      -v justdns-data:/data -v justdns-keys:/keys \
      -e JUSTDNS_DATA_DIR=/data \
      -e JUSTDNS_SECRET_KEY_PATH=/keys/master.key \
      -e JUSTDNS_CLIENTS_PATH=/data/clients.json \
      -e JUSTDNS_SCHEDULES_PATH=/data/schedules.json \
      -e JUSTDNS_AUDIT_PATH=/data/audit.log \
      "$image" >/dev/null
    echo "started $image"
    ;;
  wait)
    for _ in $(seq 1 90); do
      if [ "$(docker inspect -f '{{.State.Running}}' "$NAME" 2>/dev/null)" != "true" ]; then
        docker logs "$NAME" 2>&1 | tail -n 50 >&2 || true
        die "container exited (code $(docker inspect -f '{{.State.ExitCode}}' "$NAME" 2>/dev/null))"
      fi
      if curl -fsS "$BASE/api/health" >/dev/null 2>&1; then
        echo "healthy"
        exit 0
      fi
      sleep 2
    done
    die "health timeout"
    ;;
  setup)
    rm -f "$JAR"
    api POST /api/auth/setup "$(jq -nc --arg u "$USER_NAME" --arg p "$USER_PASS" '{username:$u,password:$p}')"
    echo "admin created"
    ;;
  login)
    rm -f "$JAR"
    api POST /api/auth/login "$(jq -nc --arg u "$USER_NAME" --arg p "$USER_PASS" '{username:$u,password:$p}')"
    status=$(jq -r .status "$WORK/body.json")
    [ "$status" = "authenticated" ] || die "login status $status"
    echo "login ok"
    ;;
  seed)
    api POST /api/rewrites "$(jq -nc --arg n "$REWRITE_NAME" --arg i "$REWRITE_IP" '{names:[$n],ips:[$i]}')"
    api POST /api/clients "$(jq -nc --arg t "$DEVICE_TARGET" --arg n "$DEVICE_NAME" '{target:$t,name:$n}')"
    api GET /api/ha/status
    node_id=$(jq -r '.nodeId // empty' "$WORK/body.json")
    [ -n "$node_id" ] || die "no nodeId"
    echo "$node_id" > "$WORK/node-id"
    echo "seeded, nodeId $node_id"
    ;;
  verify)
    api GET /api/rewrites
    jq -e --arg n "$REWRITE_NAME" --arg i "$REWRITE_IP" \
      'any(.rewrites[]; .name == $n and (.ips | index($i)))' "$WORK/body.json" >/dev/null ||
      die "rewrite $REWRITE_NAME missing"
    api GET /api/clients
    jq -e --arg t "$DEVICE_TARGET" --arg n "$DEVICE_NAME" \
      'any(.clients[]; .target == $t and .name == $n)' "$WORK/body.json" >/dev/null ||
      die "device $DEVICE_TARGET missing"
    api GET /api/ha/status
    want=$(cat "$WORK/node-id")
    got=$(jq -r '.nodeId // empty' "$WORK/body.json")
    [ "$want" = "$got" ] || die "nodeId changed: $want -> $got"
    echo "data ok (rewrite, device, nodeId $got)"
    ;;
  check-logs)
    # DNSSEC "refusing with SERVFAIL" is a normal query outcome, not a startup refusal.
    if docker logs "$NAME" 2>&1 | grep -E 'panicked|refusing' | grep -v 'SERVFAIL'; then
      die "bad log lines"
    fi
    echo "logs clean"
    ;;
  format-marker)
    image="${1:?image}"
    docker run --rm --entrypoint sh -v justdns-data:/data "$image" \
      -c 'cat /data/.justdns-format 2>/dev/null || true'
    ;;
  logs)
    docker logs "$NAME" 2>&1 || true
    ;;
  stop)
    docker stop -t 20 "$NAME" >/dev/null 2>&1 || true
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    ;;
  *)
    sed -n '2,15p' "$0"
    exit 2
    ;;
esac
