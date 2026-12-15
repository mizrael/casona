#!/bin/sh
set -eu
cd "$(dirname "$0")"
umask 077
command -v jq >/dev/null || { echo "jq is required" >&2; exit 1; }

[ -s secrets/master_key ] && [ -s secrets/mqtt_mcp_password ] && [ -s secrets/mqtt_mysa_password ] && [ -s secrets/mqtt_resideo_password ] && [ -s secrets/mqtt_tapo_password ] && [ -s secrets/go2rtc_password ] || ./init.sh
[ -s secrets/sim_node_key ] || openssl rand -base64 32 | tr -d '\n' > secrets/sim_node_key
[ -s secrets/admin_password ] || openssl rand -base64 18 | tr -d '\n' > secrets/admin_password
[ -s secrets/sim_camera_password ] || openssl rand -hex 12 > secrets/sim_camera_password
chmod 600 secrets/sim_node_key secrets/admin_password secrets/sim_camera_password

SIM_NODE_KEY="$(cat secrets/sim_node_key)"
SIM_CAMERA_PASSWORD="$(cat secrets/sim_camera_password)"
export SIM_NODE_KEY SIM_CAMERA_PASSWORD
compose() { docker compose -f docker-compose.yml -f docker-compose.dev.yml "$@"; }

compose build core esphome mcp mysa resideo discovery tapo
compose run --rm -T core user add admin --admin < secrets/admin_password 2>/dev/null || true
compose up -d
compose kill -s HUP mosquitto >/dev/null

base=https://localhost:8443/api/v1
jar="$(mktemp)"
trap 'rm -f "$jar"' EXIT
api() { curl -ksf -b "$jar" -c "$jar" -H 'origin: https://localhost:8443' -H 'content-type: application/json' "$@"; }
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
  wait_for "jq -n --rawfile k secrets/sim_node_key '{data: {host: \"sim-node\", encryption_key: \$k}}' | api -X POST $base/plugins/esphome/setup -d @- >/dev/null" 300
fi

wait_for "[ \"\$(api $base/devices | jq length)\" -ge 1 ]" 150
first="$(api "$base/devices" | jq -r 'sort_by(.name) | .[0].id')"
room="$(api "$base/rooms" | jq -r 'first(.[] | select(.name == "Living room") | .id) // empty')"
[ -n "$room" ] || room="$(jq -n '{name: "Living room", icon: "living"}' | api -X POST "$base/rooms" -d @- | jq -r .id)"
jq -n --argjson r "$room" '{room: $r}' | api -X PATCH "$base/devices/$first" -d @- >/dev/null

entities="$(api "$base/entities")"
temp="$(echo "$entities" | jq -r --arg d "$first" 'first(.[] | select(.device == $d and .unit == "°C") | .id)')"
relay="$(echo "$entities" | jq -r --arg d "$first" 'first(.[] | select(.device == $d and .kind == "switch") | .id)')"
jq -n --arg t "$temp" --arg r "$relay" \
  '{when: {state: $t, above: 22}, do: [{command: $r, name: "turn_on"}], enabled: true}' |
  api -X PUT "$base/automations/relay_on_when_warm" -d @- >/dev/null

echo "Casona: https://localhost:8443  user: admin  password: deploy/secrets/admin_password"
echo "Sim camera: 172.31.250.10, account casona, password in deploy/secrets/sim_camera_password"
echo "Sim Node 2 is left unconfigured so discovery finds it; its key is in deploy/secrets/sim_node_key"
