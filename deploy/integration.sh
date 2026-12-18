#!/bin/sh
set -eu
usage() {
  echo "usage: integration.sh add [--trust] [--accept-findings] <https url> | check|render <compose file> | remove <id> | add|remove <id> <compose file>" >&2
  exit 1
}
fail() { echo "$*" >&2; exit 1; }
action=${1:-} id='' url='' file='' trust='' accept=''
if [ $# -gt 0 ]; then shift; fi
while [ "$action" = add ] && [ $# -gt 1 ]; do
  case "$1" in
    --trust) trust=true ;;
    --accept-findings) accept=true ;;
    *) break ;;
  esac
  shift
done
case "$#:$action:$trust$accept" in
  1:add:*) url=$1 ;;
  1:check:|1:render:) file=$1 ;;
  1:remove:) id=$1 ;;
  2:add:|2:remove:) id=$1 file=$2 ;;
  *) usage ;;
esac
if [ -n "$file" ]; then
  [ -f "$file" ] || fail "No such file: $file"
  file=$(cd "$(dirname "$file")" && pwd)/$(basename "$file")
fi
cd "$(dirname "$0")"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
built_ins=$(docker compose -f docker-compose.yml config --services)
built_in() { printf '%s\n' "$built_ins" | grep -Fxq "$1"; }
image_of() { jq -r --arg id "$id" '.services[$id].image' "$1"; }
ask() {
  printf '%s [y/N] ' "$1"
  read -r answer || answer=''
  case "$answer" in y|Y|yes) ;; *) return 1 ;; esac
}
checked() {
  ./integration-check.sh "$1" > "$tmp/compose.yml"
  id=$(jq -r '.services | keys[0]' "$tmp/compose.yml")
  if built_in "$id"; then echo "error=built-in" >&2; exit 1; fi
}
case "$action" in
  check) checked "$file"; printf 'id=%s image=%s\n' "$id" "$(image_of "$tmp/compose.yml")"; exit 0 ;;
  render) checked "$file"; cat "$tmp/compose.yml"; exit 0 ;;
esac
if [ -n "$url" ]; then
  case "$url" in https://*) ;; *) fail "Only https:// URLs are allowed" ;; esac
  { curl -qfsSL --globoff --proto =https --proto-redir =https --tlsv1.2 --max-time 30 --max-filesize 65536 \
      -w '%{stderr}effective=%{url_effective}\n' "$url" 2> "$tmp/curl" || : > "$tmp/failed"; } |
    head -c 65537 > "$tmp/fetched.yml"
  grep -v '^effective=' "$tmp/curl" >&2 || true
  [ ! -e "$tmp/failed" ] || fail "Download failed"
  source=$(sed -n 's/^effective=//p' "$tmp/curl")
  [ "${#source}" -le 2048 ] || fail "Unsupported link: $url"
  printf '%s\n' "$source" | grep -Eqx 'https://[A-Za-z0-9.-]{1,253}(:[0-9]{1,5})?(/[!-~]*)?' ||
    fail "Unsupported link: $url"
  host=${source#https://}
  host=${host%%/*}
  path=${source#https://"$host"}
  host=$(printf '%s\n' "${host%%:*}" | tr '[:upper:]' '[:lower:]')
  author=${path#/}
  author=${author%%/*}
  author=${author%%[?#]*}
  case "$host" in
    github.com|raw.githubusercontent.com|gitlab.com|codeberg.org)
      printf '%s\n' "$author" | grep -Eqx '[A-Za-z0-9._-]{1,100}' || author=$host ;;
    *) author=$host ;;
  esac
  checked "$tmp/fetched.yml"
  image=$(image_of "$tmp/compose.yml")
  repository=${image%@*}
  registry=${repository%%/*}
  case "$registry" in
    *.*|*:*|localhost) rest=${repository#*/} ;;
    *) registry=docker.io rest=$repository ;;
  esac
  case "$rest" in */*) owner=${rest%%/*} ;; *) owner=library ;; esac
  case "$registry:$owner" in
    docker.io:library) publisher=docker.io ;;
    ghcr.io:*|docker.io:*|quay.io:*|registry.gitlab.com:*|codeberg.org:*) publisher=$owner ;;
    *) publisher=$registry/$owner ;;
  esac
  names="$author and $publisher"
  lower() { printf '%s\n' "$1" | tr '[:upper:]' '[:lower:]'; }
  if [ "$(lower "$author")" = "$(lower "$publisher")" ]; then names=$author; fi
  record=integrations/$id.trust
  jq . "$tmp/compose.yml"
  printf 'Source: %s\nImage: %s\n' "$source" "$image"
  if [ -f "$record" ]; then
    jq -e --arg url "$source" --arg repository "${image%@*}" \
      '.url == $url and .repository == $repository' "$record" >/dev/null ||
      fail "error=source_changed: $id was trusted from another link or image; remove it first"
    op=upgrade
    printf 'Replaces: %s\n' "$(image_of "integrations/$id.yml")"
    if [ -t 0 ]; then ask "Update $id?" || fail "Cancelled"; fi
  else
    if [ -e "integrations/$id.yml" ] || [ -e "secrets/mqtt_${id}_password" ]; then
      fail "$id is already installed; remove it first"
    fi
    op=add
    if [ -t 0 ]; then
      ask "Trust $names and install $id?" || fail "Cancelled"
    elif [ -z "$trust" ]; then
      fail "Not a terminal: pass --trust to trust $names and install $id"
    fi
  fi
  echo "Pulling and scanning the image..."
  ./installer-ops.sh prepare "$op" "$tmp/fetched.yml" > "$tmp/prepared.json"
  receipt=$(jq -r .receipt "$tmp/prepared.json")
  findings=$(jq -r 'try (.scan | fromjson |
    def safe(pattern): if type == "string" and test(pattern) then . else "?" end;
    def count: if type == "number" and . >= 0 and . <= 100000 and floor == . then . else null end;
    if .result == "scanned" then
      ([.critical, .high, .medium, .low, .fixable] | map(count)) as $n
      | if any($n[]; . == null) then "Not scanned: failed"
        elif $n | add == 0 then empty
        else "Critical \($n[0]), high \($n[1]), medium \($n[2]), low \($n[3]), fixable \($n[4])" +
          ([.top // [] | .[:5][] | objects | "\(.package | safe("^[A-Za-z0-9._+:~@/-]{1,64}$")) \(.version | safe("^[A-Za-z0-9._+:~@/-]{1,64}$"))"]
           | if length > 0 then ": " + join(", ") else "" end) +
          ([.top // [] | .[:5][] | objects | "\n\(.id | safe("^[A-Za-z0-9._:-]{1,64}$"))" +
            (.url | if type == "string" and length <= 256 and
              test("^https://[A-Za-z0-9.-]+(:[0-9]{1,5})?(/[!-~]*)?$") then " \(.)" else "" end)] | join(""))
        end
    else
      "Not scanned: \(.reason | safe("^[a-z_]{1,32}$"))" +
      ((.db | objects | .built) // null | if type == "string" and test("^[0-9]{4}-[0-9]{2}-[0-9]{2}") then ", database \(.[0:10])" else "" end)
    end) catch "Not scanned: failed"' "$tmp/prepared.json")
  if [ -n "$findings" ]; then
    printf '%s\n' "$findings"
    if [ -t 0 ]; then
      ask "Install anyway?" || { ./installer-ops.sh discard "$receipt" >/dev/null; fail "Cancelled"; }
    elif [ -z "$accept" ]; then
      ./installer-ops.sh discard "$receipt" >/dev/null
      fail "Not a terminal: pass --accept-findings to install anyway"
    fi
  fi
  ./installer-ops.sh commit "$receipt" "$tmp/fetched.yml" >/dev/null
  if [ ! -f "$record" ]; then
    jq -n --arg url "$source" --arg repository "$repository" --arg author "$author" --arg publisher "$publisher" \
      --arg time "$(date -u +%Y-%m-%dT%H:%M:%SZ)" '{$url, $repository, $author, $publisher, $time}' > "$record"
  fi
  echo "$id started; it shows under Integrations"
  exit 0
fi
echo "$id" | grep -Eq '^[a-z0-9_]{1,64}$' || fail "id must match [a-z0-9_]{1,64}"
if built_in "$id"; then fail "$id is built in"; fi
copy=$PWD/integrations/$id.yml
if [ -z "$file" ]; then
  if [ -f "$copy" ]; then
    file=$copy
  elif [ -e "secrets/mqtt_${id}_password" ]; then
    fail "$id was not added from a URL; pass its compose file"
  else
    echo "$id is not installed"
    exit 0
  fi
fi
compose() { docker compose -f docker-compose.yml -f "$file" --profile "$id" "$@"; }
compose config --services | grep -Fxq "$id" || fail "$file has no service $id"
case "$action" in
  add)
    ./mqtt-user.sh "$id"
    docker compose -f docker-compose.yml kill -s HUP mosquitto
    compose up -d --no-deps "$id"
    echo "$id started; it shows under Integrations"
    ;;
  remove)
    compose rm -sf "$id"
    image=$(./broker-image.sh)
    docker run --rm --pull never --network none -v "$PWD/mosquitto:/m" "$image" sh -ec '
      [ -e /m/passwd ] || exit 0
      grep -q "^$1:" /m/passwd || exit 0
      trap "chown 1883:1883 /m/passwd; chmod 600 /m/passwd" EXIT
      chown root:root /m/passwd
      mosquitto_passwd -D /m/passwd "$1"' _ "$id"
    docker compose -f docker-compose.yml kill -s HUP mosquitto
    rm -f "secrets/mqtt_${id}_password" "$copy" "integrations/$id.trust"
    echo "$id removed"
    ;;
esac
