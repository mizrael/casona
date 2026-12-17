#!/bin/sh
set -eu
usage() { echo "usage: integration.sh add|remove <id> <compose file>" >&2; exit 1; }
[ $# -eq 3 ] || usage
action=$1 id=$2 file=$3
echo "$id" | grep -Eq '^[a-z0-9_]{1,64}$' || { echo "id must match [a-z0-9_]{1,64}" >&2; exit 1; }
[ -f "$file" ] || { echo "No such file: $file" >&2; exit 1; }
file=$(cd "$(dirname "$file")" && pwd)/$(basename "$file")
cd "$(dirname "$0")"
if docker compose -f docker-compose.yml config --services | grep -Fxq "$id"; then
  echo "$id is built in" >&2
  exit 1
fi
compose() { docker compose -f docker-compose.yml -f "$file" --profile "$id" "$@"; }
compose config --services | grep -Fxq "$id" || { echo "$file has no service $id" >&2; exit 1; }
case "$action" in
  add)
    ./mqtt-user.sh "$id"
    docker compose -f docker-compose.yml kill -s HUP mosquitto
    compose up -d "$id"
    echo "$id started; it shows under Integrations"
    ;;
  remove)
    compose rm -sf "$id"
    image=$(./broker-image.sh)
    docker run --rm --pull never --network none -v "$PWD/mosquitto:/m" "$image" sh -ec '
      [ -e /m/passwd ] || exit 0
      chown root:root /m/passwd
      mosquitto_passwd -D /m/passwd "$1" || true
      chown 1883:1883 /m/passwd
      chmod 600 /m/passwd' _ "$id"
    rm -f "secrets/mqtt_${id}_password"
    docker compose -f docker-compose.yml kill -s HUP mosquitto
    echo "$id removed"
    ;;
  *) usage ;;
esac
