#!/bin/sh
set -eu
cd "$(dirname "$0")"
umask 077
mkdir -p secrets
chmod 700 secrets
[ -s secrets/master_key ] || openssl rand -base64 32 | tr -d '\n' > secrets/master_key
chmod 644 secrets/master_key
for user in core discovery esphome mysa resideo; do
  ./mqtt-user.sh "$user"
done
