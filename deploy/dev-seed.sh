#!/bin/sh
set -eu
cd "$(dirname "$0")"
umask 077
command -v jq >/dev/null || { echo "jq is required" >&2; exit 1; }

[ -s secrets/master_key ] || ./init.sh
[ -s secrets/mqtt_esphome_password ] || ./mqtt-user.sh esphome
[ -s secrets/sim_node_key ] || openssl rand -base64 32 | tr -d '\n' > secrets/sim_node_key
[ -s secrets/admin_password ] || openssl rand -base64 18 | tr -d '\n' > secrets/admin_password
chmod 600 secrets/sim_node_key secrets/admin_password

SIM_NODE_KEY="$(cat secrets/sim_node_key)"
export SIM_NODE_KEY
compose() { docker compose -f docker-compose.yml -f docker-compose.dev.yml --profile esphome "$@"; }

compose build core esphome
compose run --rm -T core user add admin --admin < secrets/admin_password 2>/dev/null || true
compose up -d
compose kill -s HUP mosquitto >/dev/null

base=https://localhost:8443/api/v1
jar="$(mktemp)"
trap 'rm -f "$jar"' EXIT
api() { curl -ksf -b "$jar" -c "$jar" -H 'content-type: application/json' "$@"; }
wait_for() {
  i=0
  until eval "$1"; do
    i=$((i + 1))
    [ "$i" -lt "${2:-120}" ] || { echo "timed out: $1" >&2; exit 1; }
    sleep 2
  done
}

wait_for "curl -ks -o /dev/null $base/openapi.json"
jq -n --rawfile p secrets/admin_password '{name: "admin", password: $p}' | api -X POST "$base/auth/login" -d @- >/dev/null
wait_for "api $base/plugins | jq -e 'any(.[]; .id == \"esphome\" and .online)' >/dev/null"

if [ "$(api "$base/entries" | jq length)" = 0 ]; then
  for host in sim-node sim-node-2; do
    wait_for "jq -n --arg h $host --rawfile k secrets/sim_node_key '{data: {host: \$h, encryption_key: \$k}}' | api -X POST $base/plugins/esphome/setup -d @- >/dev/null" 300
  done
fi

wait_for "[ \"\$(api $base/devices | jq length)\" -ge 2 ]" 150
devices="$(api "$base/devices")"
first="$(echo "$devices" | jq -r 'sort_by(.name) | .[0].id')"
second="$(echo "$devices" | jq -r 'sort_by(.name) | .[1].id')"
jq -n '{room: "Living room"}' | api -X PATCH "$base/devices/$first" -d @- >/dev/null
jq -n '{room: "Entrance"}' | api -X PATCH "$base/devices/$second" -d @- >/dev/null

entities="$(api "$base/entities")"
temp="$(echo "$entities" | jq -r --arg d "$first" 'first(.[] | select(.device == $d and .unit == "°C") | .id)')"
relay="$(echo "$entities" | jq -r --arg d "$first" 'first(.[] | select(.device == $d and .kind == "switch") | .id)')"
jq -n --arg t "$temp" --arg r "$relay" \
  '{when: {state: $t, above: 22}, do: [{command: $r, name: "turn_on"}], enabled: true}' |
  api -X PUT "$base/automations/relay_on_when_warm" -d @- >/dev/null

echo "Casona: https://localhost:8443  user: admin  password: deploy/secrets/admin_password"
