#!/bin/sh
set -eu
usage() {
  echo "usage: integration.sh add <https url> | check|render <compose file> | remove <id> | add|remove <id> <compose file>" >&2
  exit 1
}
fail() { echo "$*" >&2; exit 1; }
action=${1:-} id='' url='' file='' checked=''
case "$#:$action" in
  2:add) url=$2 ;;
  2:check|2:render) file=$2 ;;
  2:remove) id=$2 ;;
  3:add|3:remove) id=$2 file=$3 ;;
  *) usage ;;
esac
if [ -n "$file" ]; then
  [ -f "$file" ] || fail "No such file: $file"
  file=$(cd "$(dirname "$file")" && pwd)/$(basename "$file")
fi
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
built_ins=$(docker compose -f docker-compose.yml config --services)
built_in() { printf '%s\n' "$built_ins" | grep -Fxq "$1"; }
image_of() { jq -r --arg id "$id" '.services[$id].image' "$1"; }
if [ -n "$url" ]; then
  case "$url" in https://*) ;; *) fail "Only https:// URLs are allowed" ;; esac
  { curl -qfsSL --globoff --proto =https --proto-redir =https --tlsv1.2 --max-time 30 --max-filesize 65536 "$url" ||
      : > "$tmp/failed"; } | head -c 65537 > "$tmp/fetched.yml"
  [ ! -e "$tmp/failed" ] || fail "Download failed"
  file=$tmp/fetched.yml
fi
case "$action:$url" in
  check:|render:|add:?*)
    ./integration-check.sh "$file" > "$tmp/compose.yml"
    id=$(jq -r '.services | keys[0]' "$tmp/compose.yml")
    if built_in "$id"; then echo "error=built-in" >&2; exit 1; fi
    file=$tmp/compose.yml checked=true
    ;;
esac
case "$action" in
  check) printf 'id=%s image=%s\n' "$id" "$(image_of "$file")"; exit 0 ;;
  render) cat "$file"; exit 0 ;;
esac
echo "$id" | grep -Eq '^[a-z0-9_]{1,64}$' || fail "id must match [a-z0-9_]{1,64}"
if built_in "$id"; then fail "$id is built in"; fi
copy=$PWD/integrations/$id.yml
if [ -z "$file" ]; then
  if [ -f "$copy" ]; then
    file=$copy
  elif [ -e "secrets/mqtt_${id}_password" ]; then
    fail "$id was not added from a URL; pass its compose file"
  else
    echo "$id is not installed"
    exit 0
  fi
fi
compose() { docker compose -f docker-compose.yml -f "$file" --profile "$id" "$@"; }
compose config --services | grep -Fxq "$id" || fail "$file has no service $id"
case "$action" in
  add)
    if [ -n "$checked" ]; then
      new=$(image_of "$file")
      printf 'Integration: %s\nImage: %s\nDigest: %s\n' "$id" "${new%@*}" "${new#*@}"
      [ -f "$copy" ] && printf 'Replaces: %s\n' "$(image_of "$copy")"
      if [ -t 0 ]; then
        printf 'Install it? [y/N] '
        read -r answer || answer=
        case "$answer" in y|Y|yes) ;; *) fail "Cancelled" ;; esac
      fi
    fi
    ./mqtt-user.sh "$id"
    if [ -n "$checked" ]; then
      mkdir -p integrations
      staged=$(mktemp "integrations/.$id.XXXXXX")
      cp "$file" "$staged"
      printf '%s\n' "$url" > "integrations/$id.url"
      mv "$staged" "$copy"
    fi
    docker compose -f docker-compose.yml kill -s HUP mosquitto
    compose up -d --no-deps "$id"
    echo "$id started; it shows under Integrations"
    ;;
  remove)
    compose rm -sf "$id"
    image=$(./broker-image.sh)
    docker run --rm --pull never --network none -v "$PWD/mosquitto:/m" "$image" sh -ec '
      [ -e /m/passwd ] || exit 0
      grep -q "^$1:" /m/passwd || exit 0
      trap "chown 1883:1883 /m/passwd; chmod 600 /m/passwd" EXIT
      chown root:root /m/passwd
      mosquitto_passwd -D /m/passwd "$1"' _ "$id"
    docker compose -f docker-compose.yml kill -s HUP mosquitto
    rm -f "secrets/mqtt_${id}_password" "$copy" "integrations/$id.url"
    echo "$id removed"
    ;;
esac
