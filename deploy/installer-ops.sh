#!/bin/sh
set -eu
fail() { echo "error=$1" >&2; exit 1; }
usage() {
  echo "usage: installer-ops.sh prepare add|upgrade <file> | commit <receipt> <file> | discard <receipt>" >&2
  exit 2
}
action=${1:-} op='' receipt='' file=''
case "$action:$#" in
  prepare:3) op=$2 file=$3 ;;
  commit:3) receipt=$2 file=$3 ;;
  discard:2) receipt=$2 ;;
  *) usage ;;
esac
case "$action:$op" in prepare:add|prepare:upgrade|commit:|discard:) ;; *) usage ;; esac
if [ -n "$receipt" ]; then
  printf '%s\n' "$receipt" | grep -Eqx '[a-f0-9]{32}' || fail not_prepared
fi
umask 077
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
if [ -n "$file" ]; then
  [ -f "$file" ] || fail invalid_file
  head -c 65537 "$file" > "$tmp/input.yml"
  file=$tmp/input.yml
fi
cd "$(dirname "$0")"
receipts=integrations/.receipts
mkdir -p "$receipts"
now=$(date +%s)
built_ins=$(docker compose -f docker-compose.yml config --services)
progress() {
  [ -n "${CASONA_PROGRESS:-}" ] || return 0
  jq -nc --arg stage "$1" --argjson percent "$2" '{$stage, $percent}' > "$CASONA_PROGRESS.tmp"
  chmod 644 "$CASONA_PROGRESS.tmp"
  mv -f "$CASONA_PROGRESS.tmp" "$CASONA_PROGRESS"
}
pull() {
  if [ -z "${CASONA_PROGRESS:-}" ]; then
    docker pull -q "$image" >/dev/null 2>&1
    return
  fi
  progress download 0
  { docker pull "$image" 2>/dev/null || : > "$tmp/pull-failed"; } | {
    total=0 got=0
    while IFS= read -r line; do
      case "$line" in
        *": Pulling fs layer") total=$((total + 1)) ;;
        *": Download complete"|*": Already exists") got=$((got + 1)) ;;
        *) continue ;;
      esac
      [ "$got" -le "$total" ] || got=$total
      [ "$total" -eq 0 ] || progress download $((got * 100 / total))
    done
  }
  [ ! -e "$tmp/pull-failed" ]
}
hash_of() { openssl dgst -sha256 -r "$1" | cut -d ' ' -f 1; }
compose() { docker compose -f docker-compose.yml -f "$tmp/compose.yml" --profile "$id" "$@"; }
drop() {
  [ -f "$receipts/$1.json" ] || return 0
  ref=$(jq -r .image "$receipts/$1.json")
  pulled=$(jq -r .pulled "$receipts/$1.json")
  rm -f "$receipts/$1.json"
  if [ "$pulled" = true ] && [ -z "$(docker ps -aq --filter "ancestor=$ref")" ]; then
    docker image rm "$ref" >/dev/null 2>&1 || true
  fi
}
for old in "$receipts"/*.json; do
  [ -f "$old" ] || continue
  [ $((now - $(jq -r .created "$old"))) -le 600 ] || drop "$(basename "$old" .json)"
done
check() {
  ./integration-check.sh "$file" > "$tmp/compose.yml"
  id=$(jq -r '.services | keys[0]' "$tmp/compose.yml")
  image=$(jq -r --arg id "$id" '.services[$id].image' "$tmp/compose.yml")
  if printf '%s\n' "$built_ins" | grep -Fxq "$id"; then fail built-in; fi
  copy=integrations/$id.yml
  case "$op" in
    add)
      if [ -e "$copy" ] || [ -e "secrets/mqtt_${id}_password" ] || [ -n "$(compose ps -aq "$id")" ]; then
        fail exists
      fi
      ;;
    upgrade)
      [ -f "$copy" ] || fail not_installed
      [ "$(jq -r --arg id "$id" '.services[$id].image | split("@")[0]' "$copy")" = "${image%@*}" ] ||
        fail source_changed
      ;;
  esac
}
case "$action" in
  prepare)
    check
    hash=$(hash_of "$file")
    pulled=false
    if ! docker image inspect "$image" >/dev/null 2>&1; then
      pull || fail pull_failed
      pulled=true
    fi
    image_id=$(docker image inspect --format '{{.Id}}' "$image")
    progress scan null
    scan=$(./integration-scan.sh "$image_id")
    receipt=$(openssl rand -hex 16)
    jq -n --arg op "$op" --arg id "$id" --arg hash "$hash" --arg image "$image" \
      --arg image_id "$image_id" --arg scan "$scan" --argjson created "$(date +%s)" --argjson pulled "$pulled" \
      '{$op, $id, $hash, $image, $image_id, $scan, $created, $pulled}' > "$receipts/$receipt.json"
    jq -nc --arg receipt "$receipt" --arg id "$id" --arg digest "${image#*@}" --arg scan "$scan" \
      '{$receipt, $id, $digest, $scan}'
    ;;
  commit)
    claimed=$receipts/$receipt.claimed.$$
    mv "$receipts/$receipt.json" "$claimed" 2>/dev/null || fail not_prepared
    cp "$claimed" "$tmp/receipt.json"
    rm -f "$claimed"
    r() { jq -r ".$1" "$tmp/receipt.json"; }
    op=$(r op)
    [ "$(r hash)" = "$(hash_of "$file")" ] && [ $((now - $(r created))) -le 600 ] || fail not_prepared
    check
    [ "$id" = "$(r id)" ] && [ "$image" = "$(r image)" ] || fail not_prepared
    [ "$(docker image inspect --format '{{.Id}}' "$image" 2>/dev/null)" = "$(r image_id)" ] || fail not_prepared
    ./mqtt-user.sh "$id" >/dev/null
    staged=$(mktemp "integrations/.$id.XXXXXX")
    cp "$tmp/compose.yml" "$staged"
    mv "$staged" "$copy"
    docker compose -f docker-compose.yml kill -s HUP mosquitto >/dev/null 2>&1
    compose up -d --no-deps --no-start --pull never "$id" >/dev/null 2>&1 || fail start_failed
    container=$(compose ps -aq "$id")
    if [ "$(docker inspect --format '{{.Image}}' "$container")" != "$(r image_id)" ]; then
      compose rm -sf "$id" >/dev/null 2>&1
      fail policy_failed
    fi
    if ! ./integration-policy.sh "$id" "$container" 2> "$tmp/policy"; then
      compose rm -sf "$id" >/dev/null 2>&1
      fail "$(sed -n 's/^error=//p' "$tmp/policy" | head -n 1)"
    fi
    compose start "$id" >/dev/null 2>&1 || fail start_failed
    jq -nc --arg id "$id" --arg digest "${image#*@}" '{$id, $digest}'
    ;;
  discard)
    drop "$receipt"
    echo '{}'
    ;;
esac
