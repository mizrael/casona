#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
image=ghcr.io/example/demo@sha256:$(printf 'a%.0s' {1..64})
compose() {
  local environment=${C_ENVIRONMENT-"{CASONA_PLUGIN_ID: demo}"}
  local secrets=${C_SECRETS-"[{source: mqtt_demo_password, target: mqtt_password}]"}
  cat <<YAML
services:
  demo:
    profiles: ${C_PROFILES-[demo]}
    image: ${C_IMAGE-$image}
${C_USER-    user: '1001:1001'}
    read_only: true
    cap_drop: [ALL]
    environment: $environment
    secrets: $secrets
    networks: ${C_NETWORKS-[bus]}
    depends_on: ${C_DEPENDS-[mosquitto]}
${C_SERVICE-}
secrets:
  mqtt_demo_password:
    file: ${C_SECRET_FILE-./secrets/mqtt_demo_password}
${C_TOP-}
YAML
}
C_SERVICE='    cpus: 4' compose > "$tmp/ok.yml"
./integration-check.sh "$tmp/ok.yml" > "$tmp/ok.json"
docker compose -f docker-compose.yml -f "$tmp/ok.json" --profile demo config --format json |
  jq -e --arg image "$image" '.services.demo |
    .image == $image and .read_only and .cap_drop == ["ALL"] and .cpus == 0.5 and
    .security_opt == ["no-new-privileges:true"] and (.networks | keys) == ["bus"] and
    .user == "1001:1001" and .environment == {CASONA_PLUGIN_ID: "demo"}' >/dev/null
expect() {
  if ./integration-check.sh "$tmp/case.yml" >/dev/null 2>"$tmp/err"; then
    echo "Accepted: $1" >&2
    exit 1
  fi
  grep -Fxq "error=$1" "$tmp/err" || { echo "Expected error=$1, got $(cat "$tmp/err")" >&2; exit 1; }
}
check() {
  local expected=$2
  shift 2
  (declare -x "$@"; compose) > "$tmp/case.yml"
  expect "$expected"
}
check "host mount" "key:volumes" C_SERVICE='    volumes: [/:/host]'
check "privileged" "key:privileged" C_SERVICE='    privileged: true'
check "capability" "key:cap_add" C_SERVICE='    cap_add: [NET_ADMIN]'
check "device" "key:devices" C_SERVICE='    devices: [/dev/mem]'
check "host network" "key:network_mode" C_SERVICE='    network_mode: host'
check "ports" "key:ports" C_SERVICE='    ports: ["80:80"]'
check "build" "key:build" C_SERVICE='    build: .'
check "env file" "key:env_file" C_SERVICE='    env_file: /etc/environment'
check "container name" "key:container_name" C_SERVICE='    container_name: mosquitto'
check "hostname" "key:hostname" C_SERVICE='    hostname: mosquitto'
check "extra hosts" "key:extra_hosts" C_SERVICE='    extra_hosts: ["mosquitto:10.0.0.1"]'
check "labels" "key:labels" C_SERVICE='    labels: [a=b]'
check "extra service" "services" C_SERVICE=$'  mosquitto:\n    image: busybox'
check "alias" "networks" C_NETWORKS='{bus: {aliases: [mosquitto]}}'
check "second network" "networks" C_NETWORKS='[bus, video]'
check "other dependency" "depends-on" C_DEPENDS='[core]'
check "other secret" "secrets" C_SECRETS='[master_key]'
check "host variable" "variable" C_ENVIRONMENT="{HOME: \"\${HOME}\"}"
check "passthrough env" "environment" C_ENVIRONMENT='[HOME]'
check "escaped key" "escape" C_SERVICE='    "exte\x6eds": {file: other.yml, service: other}'
check "tag" "tag" C_SERVICE='    !!binary ZXh0ZW5kcw==: {file: other.yml, service: other}'
check "non-ascii" "not-ascii" C_ENVIRONMENT=$'{A: "\xe2\x80\x8b"}'
check "unpinned image" "image" C_IMAGE=ghcr.io/example/demo:latest
check "root user" "user" C_USER='    user: "0:0"'
check "no user" "user" C_USER=''
check "profile mismatch" "profiles" C_PROFILES='[other]'
check "secret path" "secret-file" C_SECRET_FILE=./secrets/master_key
check "extra secret" "secrets" C_TOP=$'  master_key:\n    file: ./secrets/master_key'
check "network redefined" "top-level:networks" C_TOP=$'networks:\n  bus:\n    external: true'
check "volume" "top-level:volumes" C_TOP=$'volumes:\n  data: {}'
check "include" "include" C_TOP='include: [other.yml]'
sed 's/demo/assistant/g' "$tmp/ok.yml" > "$tmp/case.yml"
expect reserved
sed 's/demo/tapo/g' "$tmp/ok.yml" > "$tmp/case.yml"
./integration-check.sh "$tmp/case.yml" >/dev/null
if ./integration.sh check "$tmp/case.yml" 2>"$tmp/err"; then
  echo "Accepted a built-in id" >&2
  exit 1
fi
grep -Fxq error=built-in "$tmp/err"
./integration.sh check "$tmp/ok.yml" | grep -Fxq "id=demo image=$image"
if ./integration.sh add http://example.invalid/compose.yml 2>"$tmp/err"; then
  echo "Accepted an http URL" >&2
  exit 1
fi
grep -Fq 'Only https://' "$tmp/err"
