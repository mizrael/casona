#!/bin/sh
set -eu
cd "$(dirname "$0")"
umask 077
mkdir -p secrets
chmod 700 secrets
[ -s secrets/master_key ] || openssl rand -base64 32 | tr -d '\n' > secrets/master_key
chmod 644 secrets/master_key
[ -s secrets/go2rtc_password ] || openssl rand -hex 32 > secrets/go2rtc_password
chmod 644 secrets/go2rtc_password
for user in core discovery esphome mysa resideo tapo; do
  ./mqtt-user.sh "$user"
done
