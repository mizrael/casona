#!/bin/sh
run=${run:-/run/installer}
active=.update/active

update_status() {
  [ -f "$active/txn" ] || return 0
  percent=${2:-null} result=${3:-} code=${4:-}
  jq -nc --arg txn "$(cat "$active/txn")" --arg from "$(cat "$active/from")" --arg to "$(cat "$active/to" 2> /dev/null)" \
    --arg stage "$1" --argjson percent "$percent" --arg result "$result" --arg code "$code" \
    '{$txn, $from, to: (if $to == "" then null else $to end), $stage, $percent,
      result: (if $result == "" then null else $result end), code: (if $code == "" then null else $code end)}' \
    > "$run/update.json.tmp" && chmod 644 "$run/update.json.tmp" && mv -f "$run/update.json.tmp" "$run/update.json"
}

env_value() { sed -n "s/^$1=//p" .env | tail -n 1; }

launch_runner() {
  image=$(cat "$active/runner")
  project=$(cat "$active/project")
  docker rm casona-update > /dev/null 2>&1 || true
  docker run -d --rm --name casona-update --pull never --network none --read-only --tmpfs /tmp \
    --cap-drop ALL --security-opt no-new-privileges --pids-limit 128 --memory 512m --cpus 1 \
    --user "$(env_value CASONA_INSTALLER_USER)" -e CASONA_DIR -e CASONA_KEEP_HOST=1 \
    -e HOME=/tmp -e DOCKER_CONFIG=/tmp/.docker \
    -v "$(env_value CASONA_DOCKER_SOCK):/var/run/docker.sock" -v "$CASONA_DIR:$CASONA_DIR" \
    -v "${project}_installer:/run/installer" -w "$CASONA_DIR" \
    --entrypoint sh "$image" "$active/bundle/upgrade.sh" "$1" > /dev/null
}

supervise() {
  while sleep 60; do
    (
      flock -n 9 || exit 0
      recover_update
    ) 9> "$run/.lock"
  done
}

runner_running() { [ -n "$(docker ps -q --filter name='^casona-update$')" ]; }

recover_update() {
  [ -d "$active" ] && ! runner_running || return 0
  [ "$(cat "$active/stage" 2> /dev/null)" != failed ] || return 0
  if [ -f "$active/runner" ] && [ -f "$active/bundle/upgrade.sh" ]; then
    launch_runner recover || true
  else
    update_status verify null failed interrupted
    rm -rf "$active"
  fi
}
