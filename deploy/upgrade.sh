#!/bin/sh
set -eu
umask 077
cd "${CASONA_DIR:?}"
active=.update/active
# shellcheck disable=SC1090,SC1091
. "${CASONA_UPDATE_LIB:-/usr/local/bin/update.sh}"
bundle=$active/bundle
mode=${1:-}
from=$(cat "$active/from")
to=$(cat "$active/to")
snapshot=/data/pre-update-$(cat "$active/txn").db
compose() { docker compose -f docker-compose.yml "$@"; }
wanted() { if [ -f built-in.sh ]; then ./built-in.sh active; else compose config --services; fi; }
up() {
  if [ -f built-in.sh ]; then
    for service in $(./built-in.sh removed); do set -- "$@" --scale "$service=0"; done
  fi
  compose up -d --no-build --pull never "$@"
}

step() {
  sync
  echo "$1" > "$active/stage.tmp"
  mv -f "$active/stage.tmp" "$active/stage"
  sync
  update_status "$1"
}

finish() {
  update_status "done" null "$1" "${2:-}"
  mv "$active" "$active.done"
  rm -rf "$active.done"
}

commit() {
  cp VERSION installed.tmp
  sync
  mv installed.tmp installed
  sync
}

services() { list=$(compose config --services 2> /dev/null) && printf '%s\n' "$list" | sort > "$1"; }

drop_services() {
  name=$(cat "$active/project")
  for service in $(comm -23 "$1" "$2"); do
    for id in $(docker ps -aq --filter "label=com.docker.compose.project=$name" --filter "label=com.docker.compose.service=$service"); do
      docker rm -f "$id" > /dev/null
    done
  done
}

broker() {
  image=$(./broker-image.sh)
  docker run --rm --pull never --network none -v "$PWD/mosquitto:/m" -v "$PWD/$active/previous:/p" \
    --entrypoint /bin/sh "$image" -c "$1"
}

stable() {
  ids=$(compose ps --orphans=false --status running -q | sort)
  [ -n "$ids" ] || return 1
  before=$(printf '%s\n' "$ids" | xargs docker inspect --format '{{.Id}} {{.State.StartedAt}}')
  sleep 15
  after=$(compose ps --orphans=false --status running -q | sort | xargs docker inspect --format '{{.Id}} {{.State.StartedAt}}')
  [ "$before" = "$after" ] && [ "$(wanted | sort)" = "$(compose ps --orphans=false --services --status running | sort)" ]
}

installer_answers() {
  tries=0
  until printf 'state - 0\n' | timeout 20 socat -t 20 - UNIX-CONNECT:/run/installer/sock 2> /dev/null | grep -q '"ok":true'; do
    tries=$((tries + 1))
    [ "$tries" -lt 15 ] || return 1
    sleep 2
  done
}

restore_failed() {
  echo failed > "$active/stage.tmp"
  mv -f "$active/stage.tmp" "$active/stage"
  update_status "done" null failed rollback_failed
  exit 1
}

rollback() {
  step rollback
  cp -R "$active/previous/LICENSES" . || restore_failed
  for file in "$active/previous/"*; do
    case "${file##*/}" in LICENSES|mosquitto.tar|services) ;; *) cp "$file" . || restore_failed ;; esac
  done
  broker 'tar -C /m -xpf /p/mosquitto.tar' || restore_failed
  [ ! -f "$active/services.new" ] || drop_services "$active/services.new" "$active/previous/services"
  compose stop core > /dev/null 2>&1 || true
  if [ ! -f "$active/restored" ]; then
    helper=casona-rollback-$(cat "$active/txn")
    docker wait "$helper" > /dev/null 2>&1 || true
    compose run --rm --no-deps --pull never --name "$helper" -T core rollback "$snapshot" > /dev/null || restore_failed
    touch "$active/restored"
    sync
  fi
  up --wait --wait-timeout 180 > /dev/null 2>&1 || restore_failed
  compose kill -s HUP mosquitto > /dev/null 2>&1 || true
  printf '%s %s\n' "$to" "$(date +%s)" > .update/failed
  finish rolled_back "$1"
  exit 1
}

images() { sed -n 's/^ *image: *//p' "$1" | sort -u; }

prune_images() {
  images docker-compose.yml > "$active/images.new"
  images "$active/previous/docker-compose.yml" | comm -23 - "$active/images.new" | while IFS= read -r image; do
    [ -n "$(docker ps -aq --filter "ancestor=$image")" ] || docker image rm "$image" > /dev/null 2>&1 || true
  done
}

apply() {
  if [ "$(cat installed)" != "$from" ] || [ "$(cat "$bundle/VERSION")" != "$to" ] || ! touch "$active/.probe"; then
    finish failed preflight_failed
    exit 1
  fi
  step backup
  if ! mkdir "$active/previous" || ! services "$active/previous/services" || ! cp -R LICENSES "$active/previous/" ||
     ! cp ./*.sh ./*.yaml docker-compose.yml VERSION "$active/previous/" ||
     ! broker 'tar -C /m -cf /p/mosquitto.tar .'; then
    finish failed backup_failed
    exit 1
  fi
  if ! compose stop core > /dev/null 2>&1 || ! compose run --rm --no-deps --pull never -T core backup "$snapshot" > /dev/null; then
    compose start core > /dev/null 2>&1 || exit 1
    finish failed backup_failed
    exit 1
  fi
  step install
  { cp -R "$bundle/LICENSES" . &&
    cp "$bundle/"*.sh "$bundle/"*.yaml "$bundle/docker-compose.yml" "$bundle/VERSION" . &&
    cp "$bundle/mosquitto/"* mosquitto/ &&
    chmod 644 mosquitto/mosquitto.conf mosquitto/acl mosquitto/acl-discovery go2rtc.yaml &&
    ./init.sh > /dev/null &&
    services "$active/services.tmp" && mv "$active/services.tmp" "$active/services.new"; } || rollback start_failed
  drop_services "$active/previous/services" "$active/services.new"
  step restart
  up --wait --wait-timeout 180 > /dev/null 2>&1 || rollback start_failed
  compose kill -s HUP mosquitto > /dev/null 2>&1 || rollback start_failed
  stable || rollback start_failed
  installer_answers || rollback start_failed
  commit
  prune_images
  finish updated
}

recover() {
  [ -d "$active" ] || exit 0
  stage=$(cat "$active/stage" 2> /dev/null || echo none)
  case "$stage" in
    failed) ;;
    none|backup)
      up > /dev/null 2>&1 || exit 1
      finish failed interrupted
      ;;
    *)
      if [ "$(cat installed)" = "$to" ]; then
        finish updated
      elif [ -f "$active/previous/mosquitto.tar" ]; then
        rollback interrupted
      else
        restore_failed
      fi
      ;;
  esac
}

case "$mode" in
  apply) apply ;;
  recover) recover ;;
  *) echo "usage: upgrade.sh apply|recover" >&2; exit 2 ;;
esac
