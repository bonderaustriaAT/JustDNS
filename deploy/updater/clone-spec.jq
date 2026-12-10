# SPDX-FileCopyrightText: 2026 JustDNS contributors
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Container-Spec fuer das Klon-Update: aus Container-Inspect + Image-Inspect des
# alten Images den Create-Body fuer das neue Image bauen.
#
# Eingaben (--argjson / --arg):
#   $c       Container-Inspect (GET /containers/{id}/json)
#   $i       Image-Inspect des alten Images (GET /images/{id}/json)
#   $n       Netze: {"<name>": {"driver": "...", "v4": bool, "v6": bool}}
#   $image   neue Image-Referenz
#   $modern  true ab API 1.44 (alle Netze beim Create, MAC je Netz)
#   $ports   Ports, die veroeffentlicht werden sollen, als Strings: ["80","9443"]
#
# Ausgabe:
#   {create: <Body fuer POST /containers/create>,
#    connect: [{name, config}]   Netze, die erst nach dem Create dazukommen (alt),
#    pin: [{name, config}]       Netze mit festgeschriebener IP/MAC (Rollback),
#    added_ports: [string]       von hier ergaenzte Ports,
#    published_ports: [string]   gewollte Ports, die der Klon veroeffentlicht,
#    notes: [string]}

def same($a; $b): $a == $b;
def drop_if_same($key; $img):
  if has($key) and same(.[$key]; $img[$key]) then del(.[$key]) else . end;

($c.Config // {}) as $cfg
| ($i.Config // {}) as $img
| ($c.Id[0:12]) as $short
| ($c.Name // "" | ltrimstr("/")) as $name
| ($c.HostConfig // {}) as $hc0
| ($hc0.NetworkMode // "default") as $mode
| ($c.NetworkSettings.Networks // {}) as $nets
| ($img.Env // []) as $ienv
| ($img.Labels // {}) as $ilabels
| ($img.ExposedPorts // {}) as $iports
| ($img.Volumes // {}) as $ivols

# --- Config: Image-Vorgaben herausrechnen ------------------------------------
| ($cfg
   | .Image = $image
   | .Env = [(.Env // [])[] | select(. as $e | any($ienv[]; . == $e) | not)
       # Versionen gehoeren dem Image, nie fest uebernehmen.
       | select(startswith("APP_VERSION=") or startswith("JUSTDNS_UPDATER_VERSION=") | not)]
   | (same($cfg.Entrypoint; $img.Entrypoint)) as $ep_same
   | (same($cfg.Cmd; $img.Cmd)) as $cmd_same
   | (if $ep_same then .Entrypoint = null else . end)
   | (if $ep_same and $cmd_same then .Cmd = null else . end)
   | .Labels = ((.Labels // {}) | with_entries(select(.key as $k | .value as $v | ($ilabels | has($k) and .[$k] == $v) | not)))
   | .ExposedPorts = ((.ExposedPorts // {}) | with_entries(select(.key as $k | $iports | has($k) | not)))
   | .Volumes = ((.Volumes // {}) | with_entries(select(.key as $k | $ivols | has($k) | not)))
   | drop_if_same("Healthcheck"; $img)
   | drop_if_same("User"; $img)
   | drop_if_same("WorkingDir"; $img)
   | drop_if_same("StopSignal"; $img)
   | drop_if_same("Shell"; $img)
   | drop_if_same("OnBuild"; $img)
   | drop_if_same("ArgsEscaped"; $img)
   | (if .Hostname == $short or .Hostname == "" then del(.Hostname) else . end)
   | (if (.Domainname // "") == "" then del(.Domainname) else . end)
   # host/container: Hostname kommt vom Host bzw. anderen Container, Create lehnt ihn ab.
   | (if $mode == "host" or ($mode | startswith("container:")) then del(.Hostname, .Domainname) else . end)
   | del(.MacAddress)
  ) as $cfg2

# --- HostConfig: anonyme Volumes uebernehmen ---------------------------------
| ([($hc0.Binds // [])[] | split(":") | .[1] // empty]) as $bind_dsts
# Anonyme Volumes aus --mount (ohne Source): Name des laufenden Volumes eintragen.
| ($hc0 | .Mounts = (if .Mounts == null then null else [.Mounts[]
    | if .Type == "volume" and ((.Source // "") == "") then
        (.Target as $t | ([($c.Mounts // [])[] | select(.Destination == $t and .Type == "volume") | .Name][0])) as $vol
        | (if $vol != null then .Source = $vol else . end)
      else . end] end)) as $hc0
| ([($hc0.Mounts // [])[] | .Target // empty]) as $mount_dsts
| ([($c.Mounts // [])[]
    | select(.Type == "volume" and (.Name // "") != "")
    | select(.Destination as $d | (any($bind_dsts[]; . == $d) or any($mount_dsts[]; . == $d)) | not)
    | "\(.Name):\(.Destination)" + (if .RW == false then ":ro" else "" end)]) as $anon
| ($hc0
   | .Binds = ((.Binds // []) + $anon)
   | (if (.Binds | length) == 0 then del(.Binds) else . end)
   # Inspect liefert Links als "/ziel:/name/alias", Create will "ziel:alias".
   | (if (.Links // null) != null then
        .Links = [.Links[] | split(":") | "\(.[0] | ltrimstr("/")):\(.[1] | split("/") | last)"]
      else . end)
  ) as $hc1

# --- Ports fuer Modul-Webserver und Dashboard-HTTPS (wenn Netz es erlaubt) ---
| ($mode == "host" or $mode == "none" or ($mode | startswith("container:"))) as $no_eps
| ([$nets | keys[] | ($n[.].driver // "unknown")] | all(. == "macvlan" or . == "ipvlan" or . == "host" or . == "null")) as $lan_only
| (($nets | length) > 0) as $has_nets
# Netz laesst keine Veroeffentlichung zu: gar keine Ports.
| (if ($no_eps | not) and (($has_nets and $lan_only) | not) then ($ports // []) else [] end) as $want
# Host-Port schon vergeben (z. B. 8080 -> 80): nicht doppelt belegen.
| ([($hc1.PortBindings // {})[] | (. // [])[] | .HostPort // empty]) as $host_ports
# Was schon im Container gebunden ist, bleibt; ergaenzt wird nur der Rest.
| ([$want[] | . as $p
     | select((($hc1.PortBindings // {}) | has("\($p)/tcp")) | not)
     | select(any($host_ports[]; . == $p) | not)]) as $add_ports
| ($hc1 | .PortBindings = ((.PortBindings // {})
     + ([$add_ports[] | {key: "\(.)/tcp", value: [{"HostIp": "", "HostPort": .}]}] | from_entries))) as $hc
# Veroeffentlicht = ergaenzt plus das, was der Container schon mitbringt.
| ([$want[] | . as $p | select(($hc.PortBindings // {}) | has("\($p)/tcp"))]) as $published
| (if ($add_ports | length) > 0 then
     ($cfg2 | .ExposedPorts = ((.ExposedPorts // {})
        + ([$add_ports[] | {key: "\(.)/tcp", value: {}}] | from_entries)))
   else $cfg2 end) as $cfg3

# --- Netze: IP/MAC auf macvlan/ipvlan festschreiben ---------------------------
| [ $nets | to_entries[]
    | .key as $net
    | .value as $ep
    | ($n[$net] // {}) as $info
    | ($info.driver // "unknown") as $drv
    | (($drv == "macvlan" or $drv == "ipvlan")) as $lan
    | ($ep.IPAMConfig // {}) as $ipam0
    | (if $lan and ($info.v4 // false) and (($ep.IPAddress // "") != "") and (($ipam0.IPv4Address // "") == "")
       then {IPv4Address: $ep.IPAddress} else {} end) as $pin4
    | (if $lan and ($info.v6 // false) and (($ep.GlobalIPv6Address // "") != "") and (($ipam0.IPv6Address // "") == "")
       then {IPv6Address: $ep.GlobalIPv6Address} else {} end) as $pin6
    | ($ipam0 + $pin4 + $pin6) as $ipam
    | ($drv == "macvlan" and (($ep.MacAddress // "") != "")) as $keep_mac
    | {
        name: $net,
        lan: $lan,
        pinned: (($pin4 + $pin6) | length > 0),
        mac: (if $keep_mac then $ep.MacAddress else null end),
        config: ({}
          + (if ($ipam | length) > 0 then {IPAMConfig: $ipam} else {} end)
          + (if ($ep.Links // null) != null then {Links: $ep.Links} else {} end)
          + (if $net != "bridge" then
               {Aliases: [($ep.Aliases // [])[] | select(. != $short and . != $c.Id)]}
             else {} end)
          + (if ($ep.DriverOpts // null) != null then {DriverOpts: $ep.DriverOpts} else {} end)
          + (if $keep_mac and $modern then {MacAddress: $ep.MacAddress} else {} end))
      }
  ] as $eps

| (if $no_eps then [] else $eps end) as $eps2
# Erstes Netz beim Create: das von NetworkMode, sonst das erste.
| (($eps2 | map(select(.name == $mode)) | .[0]) // $eps2[0] // null) as $primary
| (if $modern then $eps2
   elif $primary == null then []
   else [$primary] end) as $at_create
| (if $modern or $primary == null then []
   else [$eps2[] | select(.name != $primary.name)] end) as $later
# Vor API 1.44: MAC nur containerweit, fuer das erste Netz.
| (if ($modern | not) and $primary != null and $primary.mac != null
   then $cfg3 + {MacAddress: $primary.mac} else $cfg3 end) as $cfg4

| {
    create: ($cfg4 + {
      HostConfig: $hc,
      NetworkingConfig: {EndpointsConfig: ([$at_create[] | {key: .name, value: .config}] | from_entries)}
    }),
    connect: [$later[] | {name, config}],
    pin: [$eps2[] | select(.pinned or .mac != null) | {name, config: (.config + (if .mac != null then {MacAddress: .mac} else {} end))}],
    name: $name,
    added_ports: $add_ports,
    published_ports: $published,
    notes: ([
      (if ($modern | not) and ([$later[] | select(.mac != null)] | length) > 0
       then "Docker API below 1.44: the MAC address of extra macvlan networks cannot be kept" else empty end),
      ($eps2[] | select(.lan and (($n[.name].v4 // false) | not)) | "network \(.name) has no configured subnet, its address cannot be fixed"),
      (if ($anon | length) > 0 then "anonymous volumes carried over: \($anon | join(", "))" else empty end),
      (if ($add_ports | length) > 0 then "ports published: \($add_ports | join(", "))" else empty end)
    ])
  }
