#!/bin/bash
set -euo pipefail
[[ ${GITHUB_ACTIONS:-} == true && ${RUNNER_ENVIRONMENT:-} == github-hosted ]]
umask 077
cd "$HOME/.local/share/casona"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
origin=https://localhost:8443
api() {
  curl -qfsS --max-time 30 --cacert "$tmp/cert" -b "$tmp/cookies" -c "$tmp/cookies" \
    -H "origin: $origin" -H 'content-type: application/json' "$origin/api/v1/$1" "${@:2}"
}
docker compose cp core:/data/tls/selfsigned-cert.pem "$tmp/cert"
api first-run | jq -e '.fresh' >/dev/null
docker compose exec -T core /casona setup-code > "$tmp/code"
printf 'X-Casona-Setup-Code: %s\n' "$(cat "$tmp/code")" > "$tmp/header"
openssl rand -hex 24 | jq -R '{name:"example", password:.}' > "$tmp/admin"
api first-run/admin -H "@$tmp/header" -d "@$tmp/admin" >/dev/null
if docker compose exec -T core /casona setup-code >/dev/null 2>&1; then
  echo "Setup code was not cleared" >&2
  exit 1
fi
api auth/login -d "@$tmp/admin" >/dev/null
for attempt in {1..30}; do
  if api plugins | jq -e '[.[] | select(.online)] | length == 5' >/dev/null; then break; fi
  if [ "$attempt" = 30 ]; then echo "Plugins not ready" >&2; exit 1; fi
  sleep 2
done
openssl rand -hex 24 | jq -R '{passphrase:.}' > "$tmp/key"
api backup/export -d "@$tmp/key" > "$tmp/backup"
base64 -w0 "$tmp/backup" | jq -Rs --slurpfile key "$tmp/key" '$key[0] + {file:.}' > "$tmp/upload"
api backup/inspect -d "@$tmp/upload" | jq -e '.counts.users == 1' >/dev/null
api backup/restore -d "@$tmp/upload" >/dev/null
api auth/login -d "@$tmp/admin" >/dev/null
api first-run | jq -e '.fresh == false' >/dev/null
