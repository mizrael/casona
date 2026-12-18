#!/bin/sh
set -u
umask 077
run=${INSTALLER_RUN:-/run/installer}
max=65536
fail() { jq -nc --arg code "$1" '{ok: false, $code}'; exit 0; }
ok() { printf '%s\n' "$1" | jq -c '{ok: true} + .'; exit 0; }
cd "${CASONA_DIR:?}" || fail internal
tmp=$(mktemp -d) || fail internal
trap 'rm -rf "$tmp"' EXIT
IFS=' ' read -r op arg size extra || fail internal
[ -z "$extra" ] || fail internal
printf '%s\n' "$size" | grep -Eqx '0|[1-9][0-9]{0,5}' || fail internal
[ "$size" -le "$max" ] || fail invalid_file
id_pattern='[a-z0-9_]{1,64}'
receipt_pattern='[a-f0-9]{32}'
matches() { printf '%s\n' "$1" | grep -Eqx "$2"; }
case "$op:$arg" in
  check:-|state:-) ;;
  prepare:add:*|prepare:upgrade:*) matches "${arg#*:}" "$id_pattern" || fail internal ;;
  add:*|upgrade:*|discard:*) matches "$arg" "$receipt_pattern" || fail not_prepared ;;
  rollback:*|remove:*) matches "$arg" "$id_pattern" || fail not_installed ;;
  *) fail internal ;;
esac
case "$op" in
  check|prepare|add|upgrade) [ "$size" -gt 0 ] || fail invalid_file ;;
  *) [ "$size" -eq 0 ] || fail internal ;;
esac
file=$tmp/file
if [ "$size" -gt 0 ]; then head -c "$size" > "$file"; else : > "$file"; fi
[ "$(wc -c < "$file")" -eq "$size" ] || fail internal

code() {
  c=$(sed -n 's/^error=\([a-z_:-]*\).*/\1/p' "$tmp/err" | head -n 1)
  case "$c" in
    exists|not_installed|source_changed|not_prepared|pull_failed|start_failed|policy_failed|image_volumes|no_space|limit|busy|reserved) echo "$c" ;;
    built-in) echo reserved ;;
    image) echo not_pinned ;;
    top-level:*|key:*|value:*|secrets|secret-file|environment) echo not_allowed ;;
    invalid|invalid_file|too-large|not-ascii|escape|tag|alias|include|variable|id|services|no-file) echo invalid_file ;;
    *) echo internal ;;
  esac
}
digest_of() { jq -r --arg id "$1" '.services[$id].image | split("@")[1] // empty' "$2" 2> /dev/null; }
image_of() { jq -r --arg id "$1" '.services[$id].image // empty' "$2" 2> /dev/null; }
installed() { matches "$1" "$id_pattern" && [ -f "integrations/$1.yml" ]; }
lock() {
  exec 9> "$run/.lock" || fail internal
  flock -n 9 || fail busy
}
service() { docker compose -f docker-compose.yml ps -q --status running "$1" 2> /dev/null | head -n 1; }
receipt_op() { jq -r '.op // empty' "integrations/.receipts/$1.json" 2> /dev/null; }
receipt_id() { jq -r '.id // empty' "integrations/.receipts/$1.json" 2> /dev/null; }

fresh_database() {
  scanner=$(service scanner)
  [ -n "$scanner" ] || return 0
  state=$(timeout 5 docker exec "$scanner" casona-scan status 2> /dev/null | head -c 1024 | jq -r '.db.state // empty' 2> /dev/null)
  [ "$state" != fresh ] || return 0
  updater=$(service scanner-db)
  [ -n "$updater" ] || return 0
  timeout 120 docker exec "$updater" casona-scan update > /dev/null 2>&1 || true
}

healthy() {
  container=$(docker compose -f docker-compose.yml -f "integrations/$1.yml" --profile "$1" ps -aq "$1" 2> /dev/null | head -n 1)
  [ -n "$container" ] || return 1
  before=$(docker inspect --format '{{.RestartCount}}' "$container" 2> /dev/null) || return 1
  sleep 20
  [ "$(docker inspect --format '{{.State.Running}} {{.RestartCount}}' "$container" 2> /dev/null)" = "true $before" ]
}

restore() {
  previous=integrations/.$1.previous.yml
  [ -f "$previous" ] || return 1
  mv "$previous" "integrations/$1.yml"
  docker compose -f docker-compose.yml -f "integrations/$1.yml" --profile "$1" \
    up -d --no-deps --pull never "$1" > /dev/null 2>&1
}

case "$op" in
  check)
    timeout 15 ./integration.sh render "$file" > "$tmp/out" 2> "$tmp/err" || fail "$(code)"
    id=$(jq -r '.services | keys[0]' "$tmp/out" 2> /dev/null)
    matches "$id" "$id_pattern" || fail internal
    image=$(image_of "$id" "$tmp/out")
    current=''
    if installed "$id"; then current=$(digest_of "$id" "integrations/$id.yml"); fi
    ok "$(jq -n --arg id "$id" --arg image "${image%@*}" --arg digest "${image#*@}" --arg current "$current" \
      --slurpfile compose "$tmp/out" \
      '{$id, $image, $digest, installed: ($current != ""), compose: $compose[0]}
        + (if $current == "" then {} else {current_digest: $current} end)')"
    ;;
  prepare)
    lock
    if [ "${arg%%:*}" = add ]; then
      count=$(find integrations -maxdepth 1 -name '[a-z0-9_]*.yml' 2> /dev/null | wc -l)
      [ "$count" -lt 32 ] || fail limit
    fi
    mkdir -p "$run/progress" && chmod 755 "$run/progress"
    progress=$run/progress/${arg#*:}.json
    trap 'rm -rf "$tmp" "$progress" "$progress.tmp"' EXIT
    echo '{"stage":"download","percent":0}' > "$progress" && chmod 644 "$progress"
    fresh_database
    CASONA_PROGRESS=$progress timeout 660 ./installer-ops.sh prepare "${arg%%:*}" "$file" > "$tmp/out" 2> "$tmp/err" ||
      fail "$(code)"
    r=$(jq -ce --arg id "${arg#*:}" 'select((.receipt | type == "string") and (.scan | type == "string") and .id == $id)
      | {receipt, id, digest, scan: (.scan | .[:8192])}' "$tmp/out" 2> /dev/null) || fail internal
    ok "$r"
    ;;
  add|upgrade)
    lock
    [ "$(receipt_op "$arg")" = "$op" ] || fail not_prepared
    id=$(receipt_id "$arg")
    matches "$id" "$id_pattern" || fail not_prepared
    if [ "$op" = upgrade ]; then
      installed "$id" || fail not_installed
      cp "integrations/$id.yml" "integrations/.$id.previous.yml" || fail internal
    fi
    if ! timeout 300 ./installer-ops.sh commit "$arg" "$file" > "$tmp/out" 2> "$tmp/err"; then
      c=$(code)
      case "$op:$c" in
        upgrade:*) restore "$id" ;;
        add:start_failed|add:policy_failed|add:image_volumes) timeout 300 ./integration.sh remove "$id" > /dev/null 2>&1 ;;
      esac
      fail "$c"
    fi
    if [ "$op" = upgrade ] && ! healthy "$id"; then
      restore "$id"
      fail start_failed
    fi
    r=$(jq -ce '{id, digest}' "$tmp/out" 2> /dev/null) || fail internal
    ok "$r"
    ;;
  rollback)
    lock
    restore "$arg" || fail not_installed
    ok "$(jq -n --arg id "$arg" --arg digest "$(digest_of "$arg" "integrations/$arg.yml")" '{$id, $digest}')"
    ;;
  discard)
    lock
    timeout 60 ./installer-ops.sh discard "$arg" > /dev/null 2> "$tmp/err" || fail "$(code)"
    ok '{}'
    ;;
  remove)
    lock
    installed "$arg" || fail not_installed
    images=$(for f in "integrations/$arg.yml" "integrations/.$arg.previous.yml"; do
      [ ! -f "$f" ] || image_of "$arg" "$f"
    done)
    timeout 300 ./integration.sh remove "$arg" > /dev/null 2> "$tmp/err" || fail "$(code)"
    rm -f "integrations/.$arg.previous.yml"
    for image in $images; do
      [ -n "$(docker ps -aq --filter "ancestor=$image")" ] || docker image rm "$image" > /dev/null 2>&1 || true
    done
    ok "$(jq -n --arg id "$arg" '{$id}')"
    ;;
  state)
    list=$(for f in integrations/*.yml; do
      [ -f "$f" ] || continue
      id=$(basename "$f" .yml)
      matches "$id" "$id_pattern" || continue
      jq -nc --arg id "$id" --arg digest "$(digest_of "$id" "$f")" '{$id, $digest}'
    done | jq -sc '.')
    scanner=$(service scanner)
    status=''
    if [ -n "$scanner" ]; then
      status=$(timeout 5 docker exec "$scanner" casona-scan status 2> /dev/null | head -c 1024 | head -n 1)
    fi
    ok "$(jq -n --argjson installed "$list" --arg scanner "$status" '{$installed, $scanner}')"
    ;;
esac
