#!/bin/sh
set -eu
umask 077
fail() { echo "$*" >&2; exit 1; }
cd "$(dirname "$0")"
bundle=$PWD
root=${HOME:?}/.local/share/casona
for tool in docker openssl curl nc; do
  command -v "$tool" >/dev/null || fail "Missing: $tool"
done
case "$(uname -s):$(uname -m)" in
  Linux:x86_64|Darwin:x86_64|Darwin:arm64) ;;
  *) fail "Requires Linux x86-64 or Docker Desktop for Mac with amd64 support" ;;
esac
if [ -n "${DOCKER_CONTEXT:-}" ] || [ -z "${DOCKER_HOST:-}" ]; then
  endpoint=$(docker context inspect --format '{{.Endpoints.docker.Host}}')
else
  endpoint=$DOCKER_HOST
fi
case "$endpoint" in unix://*) ;; *) fail "Use a local Docker engine" ;; esac
version=$(docker compose version --short)
printf '%s\n' "$version" | awk -F. '{sub(/^v/, "", $1); exit !($1 > 2 || ($1 == 2 && $2 >= 24))}' ||
  fail "Docker Compose 2.24 or newer is required"
docker info --format '{{.OSType}}' | grep -qx linux || fail "Docker must run Linux containers"
export COMPOSE_PROJECT_NAME=casona
compose() { docker compose -f docker-compose.yml "$@"; }
up() {
  for service in $(./built-in.sh removed); do set -- "$@" --scale "$service=0"; done
  compose up -d --no-build --pull never --wait --wait-timeout 120 "$@"
}
compose config -q
fresh=false
storage() {
  image=$(compose config --images scanner)
  space=$(docker run --rm --pull never --network none -v /v --entrypoint df "$image" -Pk /v | awk 'END {print $4}')
  [ "$space" -ge 12582912 ] || fail "Need 12 GiB free in Docker's storage for the image scanner"
}
newer() {
  printf '%s\n%s\n' "$1" "$2" | sed 's/^v//' | awk -F. '
    NR == 1 { a = $1 * 1000000 + $2 * 1000 + $3 }
    NR == 2 { b = $1 * 1000000 + $2 * 1000 + $3 }
    END { exit !(b > a) }'
}
copy() {
  cp -R "$bundle/LICENSES" .
  cp "$bundle/"*.sh "$bundle/"*.yaml "$bundle/docker-compose.yml" "$bundle/release.pub" "$bundle/VERSION" .
}
if [ -e "$root" ]; then
  [ -f "$root/installed" ] || fail "Incomplete install at $root; not changing it"
  if cmp -s "$root/installed" "$bundle/VERSION"; then
    cd "$root"
    echo "Already installed at $root"
  else
    mkdir -p "$root/.update"
    mkdir "$root/.update/host" 2> /dev/null || fail "An update is running at $root; not changing it"
    lock=$root/.update/host
    trap 'rmdir "$lock"' EXIT
    [ ! -e "$root/.update/active" ] || fail "An update is running at $root; not changing it"
    newer "$(cat "$root/installed")" "$(cat VERSION)" ||
      fail "Installed $(cat "$root/installed") is newer than $(cat VERSION); not changing it"
    compose pull --policy always
    storage
    cd "$root"
    copy
    cp "$bundle/mosquitto/"* mosquitto/
    chmod 644 mosquitto/mosquitto.conf mosquitto/acl mosquitto/acl-discovery go2rtc.yaml
    ./init.sh
    up
    compose kill -s HUP mosquitto
    cp VERSION installed
    echo "Upgraded $root to $(cat VERSION)"
  fi
else
  containers=$(docker ps -a --format '{{.Label "com.docker.compose.project"}} {{.Image}}')
  volumes=$(docker volume ls -q)
  if printf '%s\n' "$containers" | grep -Eq '^casona | (ghcr.io/mizrael/)?casona-core([:@]|$)' ||
     printf '%s\n' "$volumes" | grep -Eq '_(core-data|mosquitto-data)$'; then
    fail "Existing deployment or data found; not creating another stack"
  fi
  for port in 8443 1884; do
    if nc -z -w 1 127.0.0.1 "$port"; then fail "Port $port is in use"; fi
  done
  mkdir -p "$(dirname "$root")"
  space=$(df -Pk "$(dirname "$root")" | awk 'END {print $4}')
  [ "$space" -ge 1048576 ] || fail "Need 1 GiB free for Casona data"
  compose pull --policy always
  storage
  mkdir "$root"
  cd "$root"
  cp -R "$bundle/mosquitto" .
  copy
  chmod 755 mosquitto
  chmod 644 mosquitto/* go2rtc.yaml
  ./init.sh
  up
  fresh=true
fi
url=https://localhost:8443
cert=$(mktemp)
trap 'rm -f "$cert"; [ -z "${lock:-}" ] || rmdir "$lock"' EXIT
tries=0
until compose cp core:/data/tls/selfsigned-cert.pem "$cert" >/dev/null 2>&1 &&
      status=$(curl -qfsS --noproxy '*' --max-time 3 --cacert "$cert" "$url/api/v1/first-run"); do
  tries=$((tries + 1))
  [ "$tries" -lt 30 ] || fail "Core not ready; check $root"
  sleep 1
done
expected=$(./built-in.sh active | sort)
started() {
  ids=$(compose ps --status running -q | sort)
  [ -n "$ids" ] || fail "No running services"
  printf '%s\n' "$ids" | xargs docker inspect --format '{{.Id}} {{.State.StartedAt}}'
}
running=$(started)
sleep 2
if [ "$running" != "$(started)" ] ||
   [ "$expected" != "$(compose ps --services --status running | sort)" ]; then
  fail "Not all services are running"
fi
case "$status" in
  '{"fresh":true}') ;;
  '{"fresh":false}') [ "$fresh" = false ] || fail "Unexpected existing users" ;;
  *) fail "Unexpected first-run status" ;;
esac
if [ "$fresh" = true ]; then cp VERSION installed; fi
if [ "$status" = '{"fresh":true}' ]; then url=$url/first-run; fi
printf 'Casona: %s\n' "$url"
openssl x509 -in "$cert" -noout -fingerprint -sha256
if [ "$status" = '{"fresh":true}' ] && [ -t 1 ]; then
  printf 'Setup code: '
  compose exec -T core /casona setup-code
fi
