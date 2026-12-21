#!/bin/sh
set -eu
delete=''
if [ "${1:-}" = -d ]; then delete=true; shift; fi
name="${1:?usage: mqtt-user.sh [-d] <name>}"
echo "$name" | grep -Eq '^[a-z0-9_]{1,64}$' || { echo "name must match [a-z0-9_]{1,64}" >&2; exit 1; }
case "$name" in state|device|command|plugin|user|assistant|installer) echo "$name is reserved" >&2; exit 1 ;; esac
passwd=passwd
[ "$name" = discovery ] && passwd='passwd-discovery'
cd "$(dirname "$0")"
umask 077
if [ -n "$delete" ]; then
  image=$(./broker-image.sh)
  docker run --rm --pull never --network none -v "$PWD/mosquitto:/m" "$image" sh -ec '
    f="/m/$2"
    [ -e "$f" ] || exit 0
    grep -q "^$1:" "$f" || exit 0
    trap "chown 1883:1883 $f; chmod 600 $f" EXIT
    chown root:root "$f"
    mosquitto_passwd -D "$f" "$1"' _ "$name" "$passwd"
  echo "MQTT user $name removed"
  exit 0
fi
mkdir -p secrets
chmod 700 secrets
secret="secrets/mqtt_${name}_password"
[ -s "$secret" ] || openssl rand -base64 32 | tr -d '\n' > "$secret"
chmod 644 "$secret"
image=$(./broker-image.sh)
docker run --rm --pull never --network none -v "$PWD/mosquitto:/m" -v "$PWD/$secret:/pw:ro" "$image" sh -ec '
  f="/m/$2"
  [ -e "$f" ] || : > "$f"
  chown root:root "$f"
  mosquitto_passwd -b "$f" "$1" "$(cat /pw)"
  chown 1883:1883 "$f"
  chmod 600 "$f"' _ "$name" "$passwd"
echo "MQTT user $name ready; secret in $secret"
