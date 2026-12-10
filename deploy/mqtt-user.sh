#!/bin/sh
set -eu
name="${1:?usage: mqtt-user.sh <name>}"
echo "$name" | grep -Eq '^[a-z0-9_]{1,64}$' || { echo "name must match [a-z0-9_]{1,64}" >&2; exit 1; }
case "$name" in state|device|command|plugin|user) echo "$name is reserved" >&2; exit 1 ;; esac
cd "$(dirname "$0")"
umask 077
mkdir -p secrets
chmod 700 secrets
secret="secrets/mqtt_${name}_password"
[ -s "$secret" ] || openssl rand -base64 32 | tr -d '\n' > "$secret"
chmod 644 "$secret"
docker run --rm -v "$PWD/mosquitto:/m" -v "$PWD/$secret:/pw:ro" eclipse-mosquitto:2 sh -c '
  [ -e /m/passwd ] || : > /m/passwd
  chown root:root /m/passwd
  mosquitto_passwd -b /m/passwd "$1" "$(cat /pw)"
  chown 1883:1883 /m/passwd
  chmod 600 /m/passwd' _ "$name"
echo "MQTT user $name ready; secret in $secret"
