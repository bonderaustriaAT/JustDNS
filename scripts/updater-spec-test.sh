#!/usr/bin/env bash
# Unit-Tests fuer deploy/updater/clone-spec.jq: Inspect rein, Create-Body raus.
# Kein Docker noetig. Usage: scripts/updater-spec-test.sh
set -euo pipefail

SPEC="$(dirname "$0")/../deploy/updater/clone-spec.jq"
FAILS=0
SHORT="0123456789ab"
ID="${SHORT}cdef0123456789abcdef0123456789abcdef0123456789abcdef01"

ok() { echo "ok   $1"; }
bad() { echo "FAIL $1" >&2; FAILS=$((FAILS + 1)); }

# spec <container> <image-inspect> <nets> <modern> <ports>
spec() {
  jq -n --argjson c "$1" --argjson i "$2" --argjson n "$3" \
    --arg image "reg/justdns:v2" --argjson modern "$4" --argjson ports "$5" -f "$SPEC"
}

# check <name> <json> <jq-filter>
check() {
  if printf '%s' "$2" | jq -e "$3" >/dev/null; then ok "$1"; else
    bad "$1"
    printf '%s\n' "$2" | jq . >&2
  fi
}

IMG='{
  "Config": {
    "Env": ["PATH=/usr/bin", "JUSTDNS_DATA_DIR=/data"],
    "Entrypoint": ["/usr/local/bin/justdns"],
    "Cmd": null,
    "Labels": {"org.opencontainers.image.version": "v1"},
    "ExposedPorts": {"53/udp": {}, "8080/tcp": {}},
    "Volumes": {"/data": {}, "/keys": {}},
    "Healthcheck": {"Test": ["CMD-SHELL", "curl -fs localhost:8080/api/health"]},
    "WorkingDir": "/",
    "User": ""
  }
}'

# --- 1: compose, anderes Projekt, Bridge, relativer Bind-Mount ----------------
C1=$(jq -n --arg id "$ID" --arg short "$SHORT" '{
  Id: $id, Name: "/justdns", Image: "sha256:old",
  Config: {
    Hostname: $short,
    Image: "reg/justdns:v1",
    Env: ["PATH=/usr/bin", "JUSTDNS_DATA_DIR=/data", "JUSTDNS_DNSSEC=true", "APP_VERSION=v0.1.0-rc1", "JUSTDNS_UPDATER_VERSION=v0.1.0"],
    Entrypoint: ["/usr/local/bin/justdns"], Cmd: null,
    Labels: {"org.opencontainers.image.version": "v1",
             "com.docker.compose.project": "mystack",
             "com.docker.compose.service": "justdns",
             "net.unraid.docker.managed": "dockerman"},
    ExposedPorts: {"53/udp": {}, "8080/tcp": {}, "9000/tcp": {}},
    Volumes: {"/data": {}, "/keys": {}},
    Healthcheck: {Test: ["CMD-SHELL", "curl -fs localhost:8080/api/health"]},
    WorkingDir: "/", User: "", MacAddress: ""
  },
  HostConfig: {
    NetworkMode: "mystack_default",
    Binds: ["/home/u/stack/conf:/conf:rw", "justdns-data:/data:rw", "justdns-keys:/keys:rw"],
    PortBindings: {"53/udp": [{HostIp: "", HostPort: "53"}]},
    RestartPolicy: {Name: "unless-stopped"}
  },
  Mounts: [
    {Type: "bind", Source: "/home/u/stack/conf", Destination: "/conf", RW: true},
    {Type: "volume", Name: "justdns-data", Destination: "/data", RW: true},
    {Type: "volume", Name: "justdns-keys", Destination: "/keys", RW: true}
  ],
  NetworkSettings: {Networks: {mystack_default: {
    Aliases: ["justdns", $short], IPAddress: "172.20.0.2", MacAddress: "02:42:ac:14:00:02",
    IPAMConfig: null, DriverOpts: null, Links: null}}}
}')
N1='{"mystack_default": {"driver": "bridge", "v4": true, "v6": false}}'
R=$(spec "$C1" "$IMG" "$N1" true '["80","443","9443"]')
check "1 image swapped" "$R" '.create.Image == "reg/justdns:v2"'
check "1 image env + stale versions removed, user env kept" "$R" '.create.Env == ["JUSTDNS_DNSSEC=true"]'
check "1 entrypoint from new image" "$R" '.create.Entrypoint == null and .create.Cmd == null'
check "1 image label dropped" "$R" '.create.Labels | has("org.opencontainers.image.version") | not'
check "1 compose + unraid labels kept" "$R" '.create.Labels["com.docker.compose.project"] == "mystack" and .create.Labels["net.unraid.docker.managed"] == "dockerman"'
check "1 healthcheck from new image" "$R" '.create | has("Healthcheck") | not'
check "1 generated hostname dropped" "$R" '.create | has("Hostname") | not'
check "1 own exposed port kept, image ones dropped" "$R" '.create.ExposedPorts | has("9000/tcp") and (has("8080/tcp") | not)'
check "1 binds keep absolute host path" "$R" '.create.HostConfig.Binds[0] == "/home/u/stack/conf:/conf:rw" and (.create.HostConfig.Binds | length) == 3'
check "1 restart policy kept" "$R" '.create.HostConfig.RestartPolicy.Name == "unless-stopped"'
check "1 ports 80/443/9443 added on bridge" "$R" '.create.HostConfig.PortBindings | has("80/tcp") and has("443/tcp") and has("9443/tcp") and has("53/udp")'
check "1 alias without short id" "$R" '.create.NetworkingConfig.EndpointsConfig.mystack_default.Aliases == ["justdns"]'
check "1 bridge not pinned" "$R" '(.pin | length) == 0 and (.create.NetworkingConfig.EndpointsConfig.mystack_default | has("IPAMConfig") | not)'
check "1 no container-wide mac" "$R" '.create | has("MacAddress") | not'
check "1 name" "$R" '.name == "justdns"'

R=$(spec "$C1" "$IMG" "$N1" true '[]')
check "1b no ports when not wanted" "$R" '.create.HostConfig.PortBindings | has("80/tcp") | not'

# --- 2: docker run, macvlan dynamisch, anonyme Volumes --------------------------
C2=$(jq -n --arg id "$ID" --arg short "$SHORT" '{
  Id: $id, Name: "/JustDNS", Image: "sha256:old",
  Config: {Hostname: $short, Image: "reg/justdns:v1",
    Env: ["PATH=/usr/bin", "JUSTDNS_DATA_DIR=/data"],
    Entrypoint: ["/usr/local/bin/justdns"], Cmd: null, Labels: {},
    Volumes: {"/data": {}, "/keys": {}}},
  HostConfig: {NetworkMode: "lan", Binds: null, AutoRemove: false},
  Mounts: [
    {Type: "volume", Name: "aaaa1111", Destination: "/data", RW: true},
    {Type: "volume", Name: "bbbb2222", Destination: "/keys", RW: false}
  ],
  NetworkSettings: {Networks: {lan: {Aliases: [$short], IPAddress: "10.77.0.5",
    GlobalIPv6Address: "fd00::5", MacAddress: "02:42:0a:4d:00:05", IPAMConfig: null}}}
}')
N2='{"lan": {"driver": "macvlan", "v4": true, "v6": true}}'
R=$(spec "$C2" "$IMG" "$N2" true '["80","443","9443"]')
check "2 ip pinned v4+v6" "$R" '.create.NetworkingConfig.EndpointsConfig.lan.IPAMConfig == {IPv4Address: "10.77.0.5", IPv6Address: "fd00::5"}'
check "2 mac kept per endpoint" "$R" '.create.NetworkingConfig.EndpointsConfig.lan.MacAddress == "02:42:0a:4d:00:05"'
check "2 pin list for rollback" "$R" '.pin == [{name: "lan", config: {IPAMConfig: {IPv4Address: "10.77.0.5", IPv6Address: "fd00::5"}, Aliases: [], MacAddress: "02:42:0a:4d:00:05"}}]'
check "2 anonymous volumes carried over" "$R" '.create.HostConfig.Binds == ["aaaa1111:/data", "bbbb2222:/keys:ro"]'
check "2 no ports on macvlan" "$R" '(.create.HostConfig.PortBindings // {}) | has("80/tcp") | not'
check "2 name kept as is" "$R" '.name == "JustDNS"'
check "2 env user-only empty" "$R" '.create.Env == []'

# Feste IP bleibt, wird nicht doppelt gepinnt.
C2b=$(printf '%s' "$C2" | jq '.NetworkSettings.Networks.lan.IPAMConfig = {IPv4Address: "10.77.0.9"}')
R=$(spec "$C2b" "$IMG" "$N2" true '[]')
check "2b fixed ip kept" "$R" '.create.NetworkingConfig.EndpointsConfig.lan.IPAMConfig.IPv4Address == "10.77.0.9"'

# --- 3: alte API (< 1.44), zwei Netze -------------------------------------------
C3=$(printf '%s' "$C2" | jq '.HostConfig.NetworkMode = "lan"
  | .NetworkSettings.Networks.backend = {Aliases: ["db"], IPAddress: "172.30.0.4", MacAddress: "02:42:ac:1e:00:04", IPAMConfig: null}')
N3='{"lan": {"driver": "macvlan", "v4": true, "v6": false}, "backend": {"driver": "bridge", "v4": true, "v6": false}}'
R=$(spec "$C3" "$IMG" "$N3" false '[]')
check "3 only primary net at create" "$R" '.create.NetworkingConfig.EndpointsConfig | keys == ["lan"]'
check "3 second net via connect" "$R" '.connect == [{name: "backend", config: {Aliases: ["db"]}}]'
check "3 legacy mac container-wide" "$R" '.create.MacAddress == "02:42:0a:4d:00:05"'
check "3 legacy endpoint without mac" "$R" '.create.NetworkingConfig.EndpointsConfig.lan | has("MacAddress") | not'
R=$(spec "$C3" "$IMG" "$N3" true '[]')
check "3b modern: both nets at create" "$R" '(.create.NetworkingConfig.EndpointsConfig | keys) == ["backend", "lan"] and (.connect | length) == 0'

# --- 4: eigener Entrypoint, Cmd wie Image ----------------------------------------
IMG4=$(printf '%s' "$IMG" | jq '.Config.Cmd = ["--serve"]')
C4=$(printf '%s' "$C1" | jq '.Config.Entrypoint = ["/bin/wrapper"] | .Config.Cmd = ["--serve"]')
R=$(spec "$C4" "$IMG4" "$N1" true '[]')
check "4 custom entrypoint keeps cmd" "$R" '.create.Entrypoint == ["/bin/wrapper"] and .create.Cmd == ["--serve"]'
C4b=$(printf '%s' "$C1" | jq '.Config.Cmd = ["--other"]')
R=$(spec "$C4b" "$IMG4" "$N1" true '[]')
check "4b image entrypoint, own cmd" "$R" '.create.Entrypoint == null and .create.Cmd == ["--other"]'

# --- 5: host / container-Netzmodus ------------------------------------------------
C5=$(printf '%s' "$C1" | jq '.HostConfig.NetworkMode = "host" | .NetworkSettings.Networks = {host: {}}')
R=$(spec "$C5" "$IMG" '{"host": {"driver": "host"}}' true '["80","443","9443"]')
check "5 host: no endpoints, no ports" "$R" '.create.NetworkingConfig.EndpointsConfig == {} and ((.create.HostConfig.PortBindings | has("80/tcp")) | not)'
C5b=$(printf '%s' "$C1" | jq '.HostConfig.NetworkMode = "container:vpn" | .NetworkSettings.Networks = {}')
R=$(spec "$C5b" "$IMG" '{}' true '["80","443","9443"]')
check "5b container mode: no endpoints" "$R" '.create.NetworkingConfig.EndpointsConfig == {}'

# --- 6: macvlan ohne Subnetz ----------------------------------------------------
R=$(spec "$C2" "$IMG" '{"lan": {"driver": "macvlan", "v4": false, "v6": false}}' true '[]')
check "6 no subnet: not pinned, note" "$R" '(.create.NetworkingConfig.EndpointsConfig.lan | has("IPAMConfig") | not) and any(.notes[]; test("no configured subnet"))'

# --- 7: Links normalisieren, Bridge ohne Aliases ----------------------------------
C7=$(printf '%s' "$C1" | jq '.HostConfig.NetworkMode = "bridge" | .HostConfig.Links = ["/redis:/justdns/cache"]
  | .NetworkSettings.Networks = {bridge: {Aliases: null, IPAddress: "172.17.0.3"}}')
R=$(spec "$C7" "$IMG" '{"bridge": {"driver": "bridge", "v4": true}}' true '[]')
check "7 links normalised" "$R" '.create.HostConfig.Links == ["redis:cache"]'
check "7 default bridge without aliases" "$R" '.create.NetworkingConfig.EndpointsConfig.bridge | has("Aliases") | not'

# --- 8: eigener Healthcheck/Hostname/User bleiben ---------------------------------
C8=$(printf '%s' "$C1" | jq '.Config.Healthcheck = {Test: ["NONE"]} | .Config.Hostname = "dns1" | .Config.User = "1000"')
R=$(spec "$C8" "$IMG" "$N1" true '[]')
check "8 own healthcheck, hostname, user kept" "$R" '.create.Healthcheck.Test == ["NONE"] and .create.Hostname == "dns1" and .create.User == "1000"'

# --- 9: anonymes Volume per --mount (ohne Source) --------------------------------
C9=$(printf '%s' "$C2" | jq '.HostConfig.Mounts = [{Type: "volume", Target: "/data"}]
  | .Mounts = [{Type: "volume", Name: "cccc3333", Destination: "/data", RW: true}]')
R=$(spec "$C9" "$IMG" "$N2" true '[]')
check "9 --mount anon volume gets its name" "$R" '.create.HostConfig.Mounts == [{Type: "volume", Target: "/data", Source: "cccc3333"}]'
check "9 not duplicated as bind" "$R" '(.create.HostConfig.Binds // []) | length == 0'

# --- 10: container-Netzmodus mit fremdem Hostnamen ------------------------------
C10=$(printf '%s' "$C1" | jq '.HostConfig.NetworkMode = "container:vpn" | .NetworkSettings.Networks = {} | .Config.Hostname = "vpnbox" | .Config.Domainname = "lan"')
R=$(spec "$C10" "$IMG" '{}' true '[]')
check "10 container mode drops hostname" "$R" '.create | (has("Hostname") or has("Domainname")) | not'

# --- 11: Host-Port 80 schon fuer anderen Port vergeben ---------------------------
C11=$(printf '%s' "$C1" | jq '.HostConfig.PortBindings = {"8080/tcp": [{HostIp: "", HostPort: "80"}]}')
R=$(spec "$C11" "$IMG" "$N1" true '["80","443","9443"]')
check "11 host port 80 not taken twice" "$R" '(.create.HostConfig.PortBindings | has("80/tcp") | not) and (.create.HostConfig.PortBindings | has("443/tcp"))'
C11b=$(printf '%s' "$C1" | jq '.HostConfig.PortBindings = {"8080/tcp": [{HostPort: "80"}], "8443/tcp": [{HostPort: "443"}], "9443/tcp": [{HostPort: "9443"}]}')
R=$(spec "$C11b" "$IMG" "$N1" true '["80","443","9443"]')
check "11b nothing added: no note" "$R" '(.notes | any(startswith("ports published:")) | not) and .added_ports == []'
# Dashboard-HTTPS fehlt als einziger Port: nur der kommt dazu.
C11c=$(printf '%s' "$C1" | jq '.HostConfig.PortBindings = {"80/tcp": [{HostPort: "80"}], "443/tcp": [{HostPort: "443"}]}')
R=$(spec "$C11c" "$IMG" "$N1" true '["80","443","9443"]')
check "11c 9443 added alone" "$R" '.create.HostConfig.PortBindings | has("9443/tcp")'
check "11c added only 9443, published all three" "$R" '.added_ports == ["9443"] and (.published_ports | sort) == ["443", "80", "9443"]'
# Host-Port 9443 schon anderweitig vergeben: nicht doppelt belegen.
C11d=$(printf '%s' "$C1" | jq '.HostConfig.PortBindings = {"7443/tcp": [{HostPort: "9443"}]}')
R=$(spec "$C11d" "$IMG" "$N1" true '["80","443","9443"]')
check "11d host port 9443 not taken twice" "$R" '(.create.HostConfig.PortBindings | has("9443/tcp") | not) and (.create.HostConfig.PortBindings | has("80/tcp"))'
check "11d 9443 not published" "$R" '(.published_ports | any(. == "9443")) | not'
# --- 11e: abgelehnte Ports fallen weg, der Rest kommt trotzdem -------------------
R=$(spec "$C1" "$IMG" "$N1" true '["9443"]')
check "11e only the dashboard port" "$R" '.added_ports == ["9443"] and (.create.HostConfig.PortBindings | (has("80/tcp") or has("443/tcp")) | not)'
check "11e exposed only for added" "$R" '.create.ExposedPorts | has("9443/tcp") and (has("80/tcp") | not)'
check "11e note names the port" "$R" '.notes | any(. == "ports published: 9443")'
# Nur 80/443 abgelehnt: 9443 bleibt.
R=$(spec "$C1" "$IMG" "$N1" true '["80","443"]')
check "11f declined dashboard port stays out" "$R" '(.published_ports | sort) == ["443", "80"]'
# Netz erlaubt keine Ports: Liste hin oder her, nichts wird veroeffentlicht.
R=$(spec "$C2" "$IMG" '{"lan": {"driver": "macvlan", "v4": true, "v6": false}}' true '["9443"]')
check "11g macvlan publishes nothing" "$R" '.added_ports == [] and .published_ports == []'

# --- 12: Label mit Image-Schluessel, eigener Wert bleibt --------------------------
C12=$(printf '%s' "$C1" | jq '.Config.Labels["org.opencontainers.image.version"] = "custom"')
R=$(spec "$C12" "$IMG" "$N1" true '[]')
check "12 overridden label value kept" "$R" '.create.Labels["org.opencontainers.image.version"] == "custom"'

if [ "$FAILS" -gt 0 ]; then
  echo "$FAILS spec test(s) failed" >&2
  exit 1
fi
echo "all spec tests passed"
