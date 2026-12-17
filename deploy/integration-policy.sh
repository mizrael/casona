#!/bin/sh
set -eu
reject() { echo "error=$1" >&2; exit 1; }
[ $# -eq 2 ] || { echo "usage: integration-policy.sh <id> <container>" >&2; exit 2; }
id=$1 container=$2
printf '%s\n' "$id" | grep -Eqx '[a-z0-9_]{1,64}' || reject policy_failed
inspect=$(docker inspect --type container "$container" 2> /dev/null) || reject policy_failed
image=$(printf '%s\n' "$inspect" | jq -r '.[0].Image // empty')
volumes=$(docker image inspect --format '{{json .Config.Volumes}}' "$image" 2> /dev/null) || reject policy_failed
case "$volumes" in null|'{}') ;; *) reject image_volumes ;; esac
printf '%s\n' "$inspect" | jq -e --arg id "$id" '
  .[0] as $c
  | $c.HostConfig as $h
  | ($c.Config.Labels["com.docker.compose.project"] // "") as $project
  | "\($project)_bus" as $bus
  | $project != ""
  and $c.Config.Labels["com.docker.compose.service"] == $id
  and $h.Privileged == false
  and (($h.CapAdd // []) | length) == 0
  and (($h.CapDrop // []) | index("ALL")) != null
  and $h.ReadonlyRootfs == true
  and (($h.SecurityOpt // []) | any(. == "no-new-privileges:true" or . == "no-new-privileges"))
  and ($c.Config.User | test("^[1-9][0-9]*(:[0-9]+)?$"))
  and $h.NanoCpus > 0 and $h.Memory > 0 and ($h.PidsLimit // 0) > 0
  and $h.NetworkMode == $bus
  and ($c.NetworkSettings.Networks | keys) == [$bus]
  and (($h.Binds // []) | length) == 0
  and (($h.Devices // []) | length) == 0
  and (($h.PortBindings // {}) | length) == 0
  and ($h.PidMode // "") == "" and ($h.UTSMode // "") == "" and ($h.UsernsMode // "") == ""
  and (($h.IpcMode // "private") | . == "private" or . == "shareable" or . == "none")
  and ($h.CgroupnsMode // "private") == "private"
  and (($c.Mounts // []) | length) == 1
  and ($c.Mounts[0] | .Type == "bind" and .Destination == "/run/secrets/mqtt_password" and .RW == false
       and (.Source | endswith("/secrets/mqtt_\($id)_password")))
' > /dev/null || reject policy_failed
