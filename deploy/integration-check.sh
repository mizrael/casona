#!/bin/sh
set -eu
reject() { echo "error=$1" >&2; exit 1; }
[ $# -eq 1 ] || { echo "usage: integration-check.sh <compose file>" >&2; exit 2; }
file=$1
command -v jq >/dev/null || reject missing-jq
[ -f "$file" ] || reject no-file
[ "$(wc -c < "$file")" -le 65536 ] || reject too-large
if LC_ALL=C grep -q '[^[:print:][:space:]]' "$file"; then reject not-ascii; fi
if grep -Fq '$' "$file"; then reject variable; fi
if grep -Fq "\\" "$file"; then reject escape; fi
if grep -Fq '!' "$file"; then reject tag; fi
if grep -Ewq 'include|extends' "$file"; then reject include; fi
config=$(docker compose -p integration-check -f "$file" config --format json \
  --no-interpolate --no-consistency --no-path-resolution 2>/dev/null) || reject invalid
printf '%s\n' "$config" | jq '
  def need(cond; code): if cond then . else error(code) end;
  def named(prefix): prefix + ":" + (if test("^[a-z_]{1,32}$") then . else "other" end);
  try (
    (.services // {}) as $services
    | need($services | length == 1; "services")
    | (keys - ["name", "services", "secrets"] | map(select(startswith("x-") | not))) as $top
    | need($top == []; $top[0] | named("top-level"))
    | ($services | keys[0]) as $id
    | need($id | test("^[a-z0-9_]{1,64}$"); "id")
    | need([$id] - ["core", "state", "device", "command", "plugin", "user", "discovery", "assistant", "installer"] != []; "reserved")
    | "mqtt_\($id)_password" as $secret
    | $services[$id] as $s
    | ($s | keys - [
        "image", "user", "environment", "command",
        "profiles", "networks", "secrets", "depends_on",
        "read_only", "cap_drop", "security_opt", "tmpfs", "cpus", "mem_limit",
        "pids_limit", "cgroup", "logging", "restart"
      ]) as $extra
    | need($extra == []; $extra[0] | named("key"))
    | need($s.profiles == [$id]; "profiles")
    | need($s.networks == {bus: null} or $s.networks == {bus: {}}; "networks")
    | need(($s.image | type) == "string" and ($s.image | length) <= 255 and
        ($s.image | test("^[a-z0-9][A-Za-z0-9._/:-]*@sha256:[a-f0-9]{64}$")); "image")
    | need(($s.user | type) == "string" and ($s.user | test("^[1-9][0-9]{0,9}(:[1-9][0-9]{0,9})?$")); "user")
    | need(($s.secrets // [{source: $secret}]) | map(.source) == [$secret]; "secrets")
    | need(($s.depends_on // {mosquitto: null}) | keys == ["mosquitto"]; "depends-on")
    | need((.secrets // {}) | keys - [$secret] == []; "secrets")
    | need((.secrets[$secret] // {file: "./secrets/\($secret)"}) | .file == "./secrets/\($secret)"; "secret-file")
    | need(($s.environment // {}) | type == "object" and all(.[]; type == "string") and
        all(keys[]; test("^[A-Za-z_][A-Za-z0-9_]{0,127}$")); "environment")
    | need($s.command == null or ($s.command | type) == "string" or
        ($s.command | type == "array" and all(.[]; type == "string")); "command")
    | {
        services: {($id): (
          {
            profiles: [$id],
            image: $s.image,
            user: $s.user,
            read_only: true,
            cap_drop: ["ALL"],
            security_opt: ["no-new-privileges:true"],
            tmpfs: ["/tmp"],
            cgroup: "private",
            cpus: 0.5,
            mem_limit: "384m",
            pids_limit: 128,
            logging: {driver: "local", options: {"max-size": "5m", "max-file": "2"}},
            restart: "unless-stopped",
            environment: ($s.environment // {}),
            secrets: [{source: $secret, target: "mqtt_password"}],
            networks: ["bus"],
            depends_on: ["mosquitto"]
          } + if $s.command == null then {} else {command: $s.command} end
        )},
        secrets: {($secret): {file: "./secrets/\($secret)"}}
      }
  ) catch ("error=\(.)\n" | halt_error(1))
'
