#!/usr/bin/env bash
# Upgrade/rollback test against published images. Used by .github/workflows/upgrade-test.yml.
# Usage: scripts/upgrade-test.sh <command> [args]
#   resolve-from <to>     previous stable tag below <to>
#   steps                 tested update steps (upgrade-baselines.txt), ascending
#   floor                 lowest version allowed to jump straight to a new release
#   pairs                 step -> next step as JSON, for the chain workflow
#   start <image>         run container on justdns-data + justdns-keys
#   wait                  wait for /api/health
#   setup                 create first admin
#   login                 login, expects status authenticated
#   seed                  add rewrite + device + settings, store nodeId
#   verify                assert rewrite, device, settings, nodeId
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
UPSTREAM_IP="9.9.9.9"
INSTANCE_NAME="upgrade-test-node"

JAR="$WORK/cookies.txt"

# Tested update steps, single source for app and CI.
BASELINES="${UT_BASELINES:-$(dirname "$0")/../crates/justdns-web/src/upgrade-baselines.txt}"

steps() {
  [ -f "$BASELINES" ] || die "baselines file $BASELINES missing"
  # Jede Zeile muss eine Stable-Version sein. Eine Zeile, die der Rust-Parser
  # verwirft (Tippfehler, BOM, Zusatztext), darf hier nicht als Pseudo-Tag
  # weiterlaufen: sonst prueft die CI etwas anderes als die App anbietet.
  local cleaned
  cleaned=$(grep -vE '^[[:space:]]*(#|$)' "$BASELINES" | sed 's/[[:space:]]//g' | sort -Vu)
  [ -n "$cleaned" ] || die "baselines file $BASELINES has no versions"
  local bad
  bad=$(printf '%s\n' "$cleaned" | grep -vxE 'v[0-9]+\.[0-9]+\.[0-9]+' || true)
  [ -z "$bad" ] || die "baselines: not vX.Y.Z versions: $(printf '%s' "$bad" | tr '\n' ' ')"
  printf '%s\n' "$cleaned"
}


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
  # Letzter Status, damit ein Aufrufer "diese alte Release kennt den Endpunkt
  # nicht" von einem echten Fehlschlag unterscheiden kann.
  printf '%s' "$code" > "$WORK/last-code"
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
  steps)
    steps
    ;;
  floor)
    steps | tail -n1
    ;;
  pairs)
    # Each step to the next one: the hops the app offers an old install.
    steps | awk 'NR>1{printf "%s{\"from\":\"%s\",\"to\":\"%s\"}", sep, prev, $0; sep=","} {prev=$0} END{print ""}' |
      sed 's/^/[/; s/$/]/'
    ;;
  one-way)
    # Einbahn-Grenzen: ab dieser Version kann eine aeltere die Daten nicht mehr
    # lesen, der Rueckfall darunter ist damit unmoeglich. Das ist kein Fehler,
    # sondern eine Eigenschaft des Releases, und muss hier stehen, damit die
    # Kette den Rueckfall dort nicht prueft und ueberall sonst streng bleibt.
    #
    #   v0.37.0  Konfiguration, Konten und Backups verschluesselt (4032634).
    #            Eine aeltere Version liest die Datei als "expected value at
    #            line 1 column 1" und startet nicht.
    #
    #   v0.48.1  ha.json unter dem Machine-Key versiegelt (39f0d50).
    #            Eine aeltere Version liest die Datei als JSON-Fehler und
    #            erzeugt eine neue NodeId.
    echo v0.37.0
    echo v0.48.1
    ;;
  rollback-possible)
    # 0 = Rueckfall von "to" auf "from" muss funktionieren, 1 = Einbahn.
    from="${1:?from}"
    to="${2:?to}"
    rc=0
    for bound in $(bash "$0" one-way); do
      # Grenze liegt ueber "from" und bei oder unter "to": dazwischen wurde
      # etwas geschrieben, das "from" nicht mehr lesen kann.
      [ "$(printf '%s
%s
' "$from" "$bound" | sort -V | head -n1)" = "$from" ] || continue
      [ "$from" = "$bound" ] && continue
      [ "$(printf '%s
%s
' "$bound" "$to" | sort -V | head -n1)" = "$bound" ] || continue
      echo "$bound"
      rc=1
    done
    exit $rc
    ;;
  latest-stable)
    # Neuestes Stable-Tag, fuer den Wochenlauf: der prueft gegen das, was ein
    # Nutzer heute bekommt, nicht gegen eine Vorabversion.
    git tag --sort=-v:refname | grep -vE -- '-' | head -n 1
    ;;
  samples)
    # Stichproben ZWISCHEN den Stufen: je Minor unter dem Mindeststand das
    # jeweils letzte Stable-Release. Genau diese Installationen springen auf eine
    # Stufe, ohne dass dieser Sprung einzeln geprueft waere. Fuer den Wochenlauf,
    # nicht fuer den Release-Lauf: die Liste waechst mit der Historie.
    floor=$(steps | tail -n1)
    known=$(steps)
    git tag --sort=v:refname | grep -vE -- '-' | while IFS= read -r tag; do
      case "$tag" in v[0-9]*.[0-9]*.[0-9]*) ;; *) continue ;; esac
      # Nur unter dem Mindeststand, und keine Stufe (die laufen schon als Kette).
      [ "$(printf '%s
%s
' "$tag" "$floor" | sort -V | head -n1)" = "$tag" ] || continue
      [ "$tag" = "$floor" ] && continue
      printf '%s
' "$known" | grep -qx "$tag" && continue
      printf '%s %s
' "$(printf '%s' "$tag" | cut -d. -f1,2)" "$tag"
    done | awk '{last[$1]=$2} END{for (m in last) print last[m]}' | sort -V
    ;;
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
    # Settings are one blob on disk and have been clobbered by a partial write
    # before, so the test carries settings over too, not just the lists. Only
    # fields the running build already reports are sent, and only fields that
    # are really stored afterwards are demanded back later. That keeps "this old
    # release ignored the field" apart from "the update lost it".
    api GET /api/settings
    cp "$WORK/body.json" "$WORK/settings-before.json"
    want=$(jq -nc --arg ip "$UPSTREAM_IP" --arg n "$INSTANCE_NAME" \
      '{customUpstreamsEnabled: true,
        customUpstreams: [{address: $ip, port: null, transport: "plain", serverName: null, path: null}],
        instanceName: $n, ipv6: true, safeSearch: true, blockTtlSecs: 77}')
    send=$(jq -nc --slurpfile have "$WORK/settings-before.json" --argjson want "$want" \
      '$want | with_entries(select(.key as $k | $have[0] | has($k)))')
    patched=$(jq -nc --slurpfile have "$WORK/settings-before.json" --argjson send "$send" \
      '$have[0] + $send')
    echo '{}' > "$WORK/settings-seeded.json"
    if api PUT /api/settings "$patched"; then
      api GET /api/settings
      jq -nc --slurpfile now "$WORK/body.json" --argjson send "$send" \
        '$send | with_entries(select(.value == $now[0][.key]))' > "$WORK/settings-seeded.json"
      dropped=$(jq -nc --argjson send "$send" --slurpfile kept "$WORK/settings-seeded.json" \
        '($send | keys) - ($kept[0] | keys)')
      [ "$dropped" = "[]" ] ||
        echo "note: this release did not store $dropped, not demanded back" >&2
    else
      code=$(cat "$WORK/last-code")
      case "$code" in
        404 | 405)
          echo "note: no settings endpoint on this release ($code), skipping that part" >&2
          ;;
        *) die "PUT /api/settings failed with HTTP ${code:-no response}" ;;
      esac
    fi
    echo "seeded, nodeId $node_id, settings $(jq -c 'keys' "$WORK/settings-seeded.json")"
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
    seeded="$WORK/settings-seeded.json"
    settings_state="NOT CHECKED (nothing was seeded)"
    if [ -s "$seeded" ] && [ "$(jq -c 'keys' "$seeded")" != "[]" ]; then
      api GET /api/settings
      miss=$(jq -r --slurpfile want "$seeded" '. as $now | $want[0] | to_entries
        | map(. as $e | ($now[$e.key]) as $got | select($got != $e.value)
              | "\($e.key): want \($e.value|tostring), got \($got|tostring)")
        | join("; ")' "$WORK/body.json")
      [ -z "$miss" ] || die "settings lost across the update -> $miss"
      settings_state="ok $(jq -c 'keys' "$seeded")"
    fi
    echo "settings: $settings_state"
    echo "data ok (rewrite, device, nodeId $got)"
    ;;
  check-logs)
    # Logs first into a file: inside an `if` condition a failing `docker logs`
    # (container gone) would otherwise end up as "logs clean".
    mkdir -p "$WORK"
    docker logs "$NAME" > "$WORK/logs.txt" 2>&1 || die "cannot read the container logs"
    # DNSSEC "refusing with SERVFAIL" is a normal query outcome, not a startup refusal.
    if grep -E 'panicked|refusing' "$WORK/logs.txt" | grep -v 'SERVFAIL'; then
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
