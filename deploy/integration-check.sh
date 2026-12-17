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
if grep -Eq '[&*]' "$file"; then reject alias; fi
if grep -Ewq 'include|extends|env_file' "$file"; then reject include; fi
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
mkdir "$dir/casonacheck"
config=$(env -i PATH="$PATH" DOCKER_CONFIG="${DOCKER_CONFIG:-${HOME:?}/.docker}" \
  docker compose --project-directory "$dir/casonacheck" -f "$file" config --format json \
  --no-interpolate --no-consistency --no-path-resolution 2>/dev/null) || reject invalid
printf '%s\n' "$config" | jq '
  def need(cond; code): if cond then . else error(code) end;
  def named(prefix): prefix + ":" + (if test("^[a-z_-]{1,32}$") then . else "other" end);
  try (
    need(.name == "casonacheck"; "top-level:name")
    | (.services // {}) as $services
    | need($services | length == 1; "services")
    | (keys - ["name", "services", "secrets"]) as $top
    | need($top == []; $top[0] | named("top-level"))
    | ($services | keys[0]) as $id
    | need($id | test("^[a-z0-9_]{1,64}$"); "id")
    | need([$id] - ["core", "state", "device", "command", "plugin", "user", "discovery", "assistant", "installer"] != []; "reserved")
    | "mqtt_\($id)_password" as $secret
    | $services[$id] as $s
    | {
        profiles: [$id],
        user: "1001:1001",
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
        secrets: [{source: $secret, target: "mqtt_password"}],
        networks: ["bus"],
        depends_on: ["mosquitto"]
      } as $template
    | ($template + {
        networks: {bus: null},
        depends_on: {mosquitto: {condition: "service_started", required: true}}
      }) as $accepted
    | ($s | keys - ["image", "environment"] - ($template | keys)) as $extra
    | need($extra == []; $extra[0] | named("key"))
    | ([$template | keys[] | select(. as $k | $s | has($k)) |
        select(. as $k | $s[$k] != $accepted[$k] and
          ($k != "networks" or $s.networks != {bus: {}}))]) as $changed
    | need($changed == []; $changed[0] | named("value"))
    | need(($s.image | type) == "string" and ($s.image | length) <= 255 and
        ($s.image | test("^[a-z0-9][A-Za-z0-9._/:-]*@sha256:[a-f0-9]{64}$")); "image")
    | ($s.environment // {}) as $environment
    | need($environment | type == "object" and length <= 32 and all(.[]; type == "string") and
        all(keys[]; test("^[A-Za-z_][A-Za-z0-9_]{0,127}$") and . != "PATH" and . != "DOCKER_CONFIG") and
        (to_entries | map(.key + .value) | add // "" | length) <= 4096; "environment")
    | need((.secrets // {}) | keys - [$secret] == []; "secrets")
    | need((.secrets[$secret] // {file: "./secrets/\($secret)"}) | .file == "./secrets/\($secret)" and
        (keys - ["file", "name"]) == []; "secret-file")
    | {
        services: {($id): ($template + {image: $s.image, environment: $environment})},
        secrets: {($secret): {file: "./secrets/\($secret)"}}
      }
    | need([.. | strings | select(contains("$"))] == []; "variable")
  ) catch ("error=\(.)\n" | halt_error(1))
'
