#!/bin/sh
set -u
umask 077
run=${INSTALLER_RUN:-/run/installer}
max=65536
bundle_max=1048576
active=.update/active
# shellcheck disable=SC1091
. "$(dirname "$0")/update.sh"
fail() { jq -nc --arg code "$1" '{ok: false, $code}'; exit 0; }
ok() { printf '%s\n' "$1" | jq -c '{ok: true} + .'; exit 0; }
cd "${CASONA_DIR:?}" || fail internal
tmp=$(mktemp -d) || fail internal
trap 'rm -rf "$tmp"' EXIT
IFS=' ' read -r op arg size extra || fail internal
[ -z "$extra" ] || fail internal
printf '%s\n' "$size" | grep -Eqx '0|[1-9][0-9]{0,6}' || fail internal
case "$op" in update) [ "$size" -le $((512 + bundle_max)) ] || fail invalid_file ;; *) [ "$size" -le "$max" ] || fail invalid_file ;; esac
id_pattern='[a-z0-9_]{1,64}'
receipt_pattern='[a-f0-9]{32}'
matches() { printf '%s\n' "$1" | grep -Eqx "$2"; }
case "$op:$arg" in
  check:-|state:-) ;;
  update:*) matches "$arg" '(256|384|512):v[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}' || fail internal
    expected=${arg#*:} arg=${arg%%:*} ;;
  prepare:add:*|prepare:upgrade:*) matches "${arg#*:}" "$id_pattern" || fail internal ;;
  add:*|upgrade:*|discard:*) matches "$arg" "$receipt_pattern" || fail not_prepared ;;
  rollback:*|remove:*|reinstall:*) matches "$arg" "$id_pattern" || fail not_installed ;;
  *) fail internal ;;
esac
case "$op" in
  check|prepare|add|upgrade) [ "$size" -gt 0 ] || fail invalid_file ;;
  update) [ "$size" -gt "$arg" ] || fail invalid_file ;;
  *) [ "$size" -eq 0 ] || fail internal ;;
esac
file=$tmp/file
if [ "$size" -gt 0 ]; then timeout 60 head -c "$size" > "$file"; else : > "$file"; fi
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
newer() {
  printf '%s\n%s\n' "$1" "$2" | sed 's/^v//' | awk -F. '
    NR == 1 { a = $1 * 1000000 + $2 * 1000 + $3 }
    NR == 2 { b = $1 * 1000000 + $2 * 1000 + $3 }
    END { exit !(b > a) }'
}
installed() { matches "$1" "$id_pattern" && [ -f "integrations/$1.yml" ]; }
lock() {
  exec 9> "$run/.lock" || fail internal
  flock -n 9 || fail busy
  [ ! -e "$active" ] && [ ! -e .update/host ] || fail busy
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
    if ! installed "$arg"; then
      timeout 300 ./built-in.sh uninstall "$arg" > /dev/null 2> "$tmp/err" || fail "$(code)"
      ok "$(jq -n --arg id "$arg" '{$id}')"
    fi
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
  reinstall)
    lock
    timeout 300 ./built-in.sh reinstall "$arg" > /dev/null 2> "$tmp/err" || fail "$(code)"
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
    updates=false
    if [ -f installed ] && [ -f release.pub ] && [ -w .update ]; then updates=true; fi
    built_ins=$(timeout 10 ./built-in.sh state 2> /dev/null | jq -ce '{built_in, removed}' 2> /dev/null) || built_ins='{}'
    ok "$(jq -n --argjson installed "$list" --arg scanner "$status" --argjson updates "$updates" \
      --argjson built_ins "$built_ins" '{$installed, $scanner, $updates} + $built_ins')"
    ;;
  update)
    lock
    [ -f installed ] && [ -f release.pub ] && [ -w .update ] || fail not_release
    mkdir "$active" 2> /dev/null || fail busy
    [ ! -e .update/host ] || { rm -rf "$active"; fail busy; }
    trap 'rm -rf "$tmp"; [ -f "$active/runner" ] || rm -rf "$active"' EXIT
    if ! openssl rand -hex 16 > "$active/txn" || ! cp installed "$active/from" || ! echo "$expected" > "$active/to"; then
      fail internal
    fi
    stage=verify
    fail() {
      update_status "$stage" null failed "$1"
      jq -nc --arg code "$1" '{ok: false, $code}'
      exit 0
    }
    update_status verify
    head -c "$arg" "$file" > "$tmp/sig"
    tail -c +"$((arg + 1))" "$file" > "$tmp/bundle.tgz"
    openssl dgst -sha256 -verify release.pub -signature "$tmp/sig" "$tmp/bundle.tgz" > /dev/null 2>&1 || fail bad_signature
    timeout 30 gzip -t "$tmp/bundle.tgz" 2> /dev/null || fail invalid_file
    gzip -dc "$tmp/bundle.tgz" | head -c $((8 * bundle_max + 1)) > "$tmp/bundle.tar"
    [ "$(wc -c < "$tmp/bundle.tar")" -le $((8 * bundle_max)) ] || fail invalid_file
    tar -tf "$tmp/bundle.tar" > "$tmp/names" 2> /dev/null || fail invalid_file
    [ "$(wc -l < "$tmp/names")" -le 64 ] && [ "$(sort "$tmp/names" | uniq -d)" = '' ] || fail invalid_file
    grep -Evqx 'bundle(/[A-Za-z0-9_-][A-Za-z0-9._-]*)*/?' "$tmp/names" && fail invalid_file
    tar -tvf "$tmp/bundle.tar" 2> /dev/null | cut -c 1 | grep -qv '^[-d]$' && fail invalid_file
    mkdir "$tmp/x"
    tar -xof "$tmp/bundle.tar" -C "$tmp/x" 2> /dev/null || fail invalid_file
    to=$(head -c 16 "$tmp/x/bundle/VERSION" 2> /dev/null | head -n 1)
    matches "$to" 'v[0-9]{1,3}\.[0-9]{1,3}\.[0-9]{1,3}' || fail invalid_file
    newer "$(cat installed)" "$to" || fail not_newer
    [ "$to" = "$expected" ] || fail invalid_file
    if [ -f .update/failed ]; then
      read -r failed at < .update/failed || true
      [ "$failed" != "$to" ] || [ $(($(date +%s) - ${at:-0})) -ge 3600 ] || fail throttled
    fi
    update_status verify
    docker compose --project-directory . --env-file .env -f "$tmp/x/bundle/docker-compose.yml" config --format json \
      > "$tmp/config.json" 2> /dev/null || fail invalid_file
    name=$(docker compose -f docker-compose.yml config --format json 2> /dev/null | jq -r .name)
    printf '%s\n' "$name" > "$active/project"
    jq -e --arg name "$name" '.name == $name and (.services | length > 0) and all(.services[];
      (has("build") | not) and (.image | test("^ghcr\\.io/mizrael/casona-[a-z0-9-]+@sha256:[a-f0-9]{64}$")))
      and (.services.installer.image | type == "string")' "$tmp/config.json" > /dev/null || fail invalid_file
    scanner=$(docker compose -f docker-compose.yml config --images scanner 2> /dev/null)
    space=$(docker run --rm --pull never --network none -v /v --entrypoint df "$scanner" -Pk /v 2> /dev/null | awk 'END {print $4}')
    [ "${space:-0}" -ge 5242880 ] || fail no_space
    jq -r '[.services[].image] | unique | .[]' "$tmp/config.json" > "$tmp/images"
    total=$(wc -l < "$tmp/images") pulled=0
    stage=download
    while IFS= read -r image; do
      update_status download $((pulled * 100 / total))
      timeout 900 docker pull -q "$image" > /dev/null 2>&1 || fail pull_failed
      pulled=$((pulled + 1))
    done < "$tmp/images"
    cp -R "$tmp/x/bundle" "$active/bundle" || fail internal
    jq -r .services.installer.image "$tmp/config.json" > "$active/runner.tmp" || fail internal
    stage=backup
    update_status backup
    mv "$active/runner.tmp" "$active/runner"
    if ! launch_runner apply; then
      rm -f "$active/runner"
      fail start_failed
    fi
    ok '{}'
    ;;
esac
