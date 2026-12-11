#!/bin/sh
set -eu
usage() { echo "usage: local-cert.sh [--force] [name-or-ip ...]" >&2; exit 2; }
force=0
if [ "${1:-}" = --force ]; then force=1; shift; fi
for name in "$@"; do
  case "$name" in ''|-*|*[!A-Za-z0-9.:*-]*) usage ;; esac
done
command -v mkcert >/dev/null || { echo "mkcert not found; run: brew install mkcert" >&2; exit 1; }
cd "$(dirname "$0")"
core=$(docker compose ps -aq core)
[ -n "$core" ] || { echo "core container not found; start the stack first (set COMPOSE_PROJECT_NAME if you use -p)" >&2; exit 1; }
# shellcheck disable=SC2016
check='if [ "$1" = 0 ] && { [ -e /data/tls/cert.pem ] || [ -e /data/tls/key.pem ]; }; then echo "/data/tls already has cert.pem or key.pem; rerun with --force to replace them" >&2; exit 3; fi'
docker run --rm --network none --volumes-from "$core:ro" busybox:1 sh -c "$check" _ "$force"
mkcert -install
umask 077
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkcert -cert-file "$tmp/cert.pem" -key-file "$tmp/key.pem" localhost 127.0.0.1 ::1 "$@"
COPYFILE_DISABLE=1 tar -C "$tmp" -cf - cert.pem key.pem | docker run --rm -i --network none --volumes-from "$core" busybox:1 sh -c "set -e
  $check"'
  mkdir -p /data/tls
  new=$(mktemp -d /data/tls/.new.XXXXXX)
  tar -xof - -C "$new" cert.pem key.pem
  chown 65532:65532 /data/tls "$new/cert.pem" "$new/key.pem"
  chmod 700 /data/tls
  chmod 644 "$new/cert.pem"
  chmod 600 "$new/key.pem"
  mv -f "$new/key.pem" /data/tls/key.pem
  mv -f "$new/cert.pem" /data/tls/cert.pem
  rmdir "$new"' _ "$force"
want=$(openssl x509 -in "$tmp/cert.pem" -noout -fingerprint -sha256)
docker restart "$core" >/dev/null
port=$(docker port "$core" 8443/tcp | head -n 1)
port=${port##*:}
served=
for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15; do
  sleep 2
  served=$(openssl s_client -connect "localhost:$port" -servername localhost </dev/null 2>/dev/null | openssl x509 -noout -fingerprint -sha256 2>/dev/null) || served=
  [ "$served" = "$want" ] && break
done
[ "$served" = "$want" ] || { echo "core restarted but does not serve the new certificate on localhost:$port; check docker logs $core" >&2; exit 1; }
echo "Installed a mkcert certificate for localhost 127.0.0.1 ::1 $* and restarted core"
