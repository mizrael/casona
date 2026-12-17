#!/bin/sh
set -eu
[ $# -eq 1 ] || { echo "usage: integration-scan.sh <image id>" >&2; exit 2; }
image=$1
not_scanned() { printf '{"v":1,"result":"not_scanned","reason":"%s"}\n' "$1"; exit 0; }
printf '%s\n' "$image" | grep -Eqx 'sha256:[a-f0-9]{64}' || not_scanned failed
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
watch() {
  (
    sleep "$1" &
    timer=$!
    trap 'kill "$timer" 2>/dev/null; exit 0' TERM
    wait "$timer"
    : > "$tmp/timeout"
    shift
    kill "$@" 2>/dev/null
  ) >/dev/null 2>&1 &
  dog=$!
}
unwatch() { kill "$dog" 2>/dev/null || true; wait "$dog" 2>/dev/null || true; }
within() {
  limit=$1
  shift
  "$@" > "$tmp/within" 2>/dev/null &
  pid=$!
  watch "$limit" "$pid"
  status=0
  wait "$pid" 2>/dev/null || status=1
  unwatch
  [ ! -e "$tmp/timeout" ] || return 1
  cat "$tmp/within"
  return "$status"
}
scanner=$(within 30 docker compose -f docker-compose.yml ps -q --status running scanner) || scanner=''
printf '%s\n' "$scanner" | grep -Eqx '[a-f0-9]{12,64}' || not_scanned unavailable
size=$(within 30 docker image inspect --format '{{.Size}}' "$image") || not_scanned failed
printf '%s\n' "$size" | grep -Eqx '[0-9]{1,12}' || not_scanned failed
[ "$size" -le 2147483648 ] || not_scanned too_big
free=$(within 30 docker exec "$scanner" df -Pk /work | awk 'END {print $4}') || not_scanned failed
printf '%s\n' "$free" | grep -Eqx '[0-9]{1,15}' || not_scanned failed
[ "$free" -ge $((size / 1024 + 1048576)) ] || not_scanned no_space
mkfifo "$tmp/archive" "$tmp/result"
docker save "$image" > "$tmp/archive" 2>/dev/null &
save=$!
docker exec -i "$scanner" casona-scan image < "$tmp/archive" > "$tmp/result" 2>/dev/null &
scan=$!
head -c 4097 < "$tmp/result" > "$tmp/out" &
cap=$!
watch 600 "$save" "$scan" "$cap"
status=0
wait "$cap" 2>/dev/null || status=1
wait "$scan" 2>/dev/null || status=1
wait "$save" 2>/dev/null || status=1
unwatch
[ ! -e "$tmp/timeout" ] || not_scanned timeout
[ "$status" -eq 0 ] || not_scanned failed
[ "$(wc -c < "$tmp/out")" -le 4096 ] || not_scanned failed
[ "$(wc -l < "$tmp/out")" -eq 1 ] || not_scanned failed
jq -cse 'if length == 1 and (.[0] | type == "object" and .v == 1 and
  (.result == "scanned" or .result == "not_scanned")) then .[0] else error("invalid") end' "$tmp/out" 2>/dev/null ||
  not_scanned failed
