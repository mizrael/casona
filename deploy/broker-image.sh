#!/bin/sh
set -eu
image=$(docker compose -f docker-compose.yml config --images mosquitto)
case "$image" in
  *@sha256:*) ;;
  casona-mosquitto) docker compose -f docker-compose.yml build -q mosquitto >&2 ;;
  *) echo "Unexpected broker image: $image" >&2; exit 1 ;;
esac
printf '%s\n' "$image"
