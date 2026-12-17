#!/bin/sh
set -eu
[ $# -eq 1 ] || { echo "usage: integration-scan.sh <image id>" >&2; exit 2; }
image=$1
not_scanned() { printf '{"v":1,"result":"not_scanned","reason":"%s"}\n' "$1"; exit 0; }
printf '%s\n' "$image" | grep -Eqx 'sha256:[a-f0-9]{64}' || not_scanned failed
cd "$(dirname "$0")"
scanner=$(docker compose -f docker-compose.yml ps -q --status running scanner 2>/dev/null) || scanner=''
printf '%s\n' "$scanner" | grep -Eqx '[a-f0-9]{12,64}' || not_scanned unavailable
size=$(docker image inspect --format '{{.Size}}' "$image" 2>/dev/null) || not_scanned failed
printf '%s\n' "$size" | grep -Eqx '[0-9]{1,12}' || not_scanned failed
[ "$size" -le 2147483648 ] || not_scanned too_big
free=$(docker exec "$scanner" df -Pk /work 2>/dev/null | awk 'END {print $4}') || not_scanned failed
printf '%s\n' "$free" | grep -Eqx '[0-9]{1,15}' || not_scanned failed
[ "$free" -ge $((size / 1024 + 1048576)) ] || not_scanned no_space
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkfifo "$tmp/archive" "$tmp/result"
docker save "$image" > "$tmp/archive" 2>/dev/null &
save=$!
docker exec -i "$scanner" casona-scan image < "$tmp/archive" > "$tmp/result" 2>/dev/null &
scan=$!
head -c 4096 < "$tmp/result" > "$tmp/out" &
cap=$!
(
  sleep 600 &
  timer=$!
  trap 'kill "$timer" 2>/dev/null; exit 0' TERM
  wait "$timer"
  : > "$tmp/timeout"
  kill "$save" "$scan" "$cap" 2>/dev/null
) >/dev/null 2>&1 &
dog=$!
status=0
wait "$cap" 2>/dev/null || status=1
wait "$scan" 2>/dev/null || status=1
wait "$save" 2>/dev/null || status=1
kill "$dog" 2>/dev/null || true
wait "$dog" 2>/dev/null || true
[ ! -e "$tmp/timeout" ] || not_scanned timeout
[ "$status" -eq 0 ] || not_scanned failed
head -n 1 "$tmp/out" | jq -ce 'select(.v == 1 and (.result == "scanned" or .result == "not_scanned"))' 2>/dev/null ||
  not_scanned failed
