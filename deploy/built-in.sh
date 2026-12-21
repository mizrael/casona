#!/bin/sh
set -eu
usage() {
  echo "usage: built-in.sh active | removed | state | uninstall <id> | reinstall <id>" >&2
  exit 2
}
fail() { echo "error=$1" >&2; exit 1; }
action=${1:-} id=''
case "$action:$#" in
  active:1|removed:1|state:1) ;;
  uninstall:2|reinstall:2) id=$2 ;;
  *) usage ;;
esac
cd "$(dirname "$0")"
marks=integrations/.removed
compose() { docker compose -f docker-compose.yml "$@"; }
services() { compose config --services; }
removed() { services | while IFS= read -r s; do [ ! -e "$marks/$s" ] || echo "$s"; done; }
plugins='[.services | to_entries[] | select(.value.environment.CASONA_PLUGIN_ID? == .key) | .key]'
ids() { compose config --format json | jq -r "${plugins}[]"; }
built_in() { printf '%s\n' "$id" | grep -Eqx '[a-z0-9_]{1,64}' && ids | grep -Fxq "$id"; }
case "$action" in
  active) services | while IFS= read -r s; do [ -e "$marks/$s" ] || echo "$s"; done ;;
  removed) removed ;;
  state)
    marked=$(for f in "$marks"/*; do [ ! -f "$f" ] || basename "$f"; done | jq -Rsc 'split("\n") | map(select(. != ""))')
    compose config --format json | jq -c --argjson marked "$marked" '
      '"$plugins"' as $ids
      | {built_in: $ids, removed: [$ids[] | select(. as $id | $marked | index($id))]}'
    ;;
  uninstall)
    built_in || fail not_installed
    compose rm -sf "$id" > /dev/null 2>&1 || fail internal
    ./mqtt-user.sh -d "$id" > /dev/null || fail internal
    compose kill -s HUP mosquitto > /dev/null 2>&1 || fail internal
    mkdir -p "$marks"
    : > "$marks/$id"
    echo "$id removed"
    ;;
  reinstall)
    built_in && [ -e "$marks/$id" ] || fail not_installed
    ./mqtt-user.sh "$id" > /dev/null || fail internal
    compose kill -s HUP mosquitto > /dev/null 2>&1 || fail internal
    compose up -d --no-deps --no-build --pull never "$id" > /dev/null 2>&1 || fail start_failed
    rm -f "$marks/$id"
    echo "$id started"
    ;;
esac
