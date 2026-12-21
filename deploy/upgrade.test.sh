#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
deploy=$PWD
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
mkdir -p "$tmp/bin"
cat > "$tmp/bin/docker" <<'SH'
#!/bin/sh
echo "$*" >> "$FAKE_LOG"
case "$*" in
  *"config --services"*) cat services ;;
  *"config --images mosquitto"*) echo broker@sha256:1 ;;
  *" up "*) if [ -e "$FAKE_UP_FAILS" ]; then rm "$FAKE_UP_FAILS"; exit 1; fi ;;
  *"ps --orphans=false --status running -q"*) echo c1 ;;
  *"ps --orphans=false --services --status running"*) cat running 2> /dev/null || cat services ;;
  *"ps -q --filter name="*) ;;
  inspect*) echo "c1 started" ;;
  *) exit 0 ;;
esac
SH
printf '#!/bin/sh\n' > "$tmp/bin/sleep"
printf '#!/bin/sh\necho '"'"'{"ok":true}'"'"'\n' > "$tmp/bin/socat"
printf '#!/bin/sh\nshift\nexec "$@"\n' > "$tmp/bin/timeout"
chmod +x "$tmp/bin/docker" "$tmp/bin/sleep" "$tmp/bin/socat" "$tmp/bin/timeout"
export PATH="$tmp/bin:$PATH" FAKE_LOG=$tmp/log FAKE_UP_FAILS=$tmp/up-fails

setup() {
  rm -rf "$tmp/dir" "$tmp/log" "$tmp/up-fails"
  dir=$tmp/dir
  mkdir -p "$dir/LICENSES" "$dir/mosquitto" "$dir/.update/active/bundle/LICENSES" "$dir/.update/active/bundle/mosquitto"
  cd "$dir"
  printf 'core\nmosquitto\n' > services
  echo old > docker-compose.yml
  echo old > go2rtc.yaml
  printf 'X=1\n' > .env
  echo key > release.pub
  echo v1.0.0 > VERSION
  echo v1.0.0 > installed
  printf '#!/bin/sh\n' > init.sh
  cp "$deploy/broker-image.sh" "$deploy/upgrade.sh" .
  b=.update/active/bundle
  echo new > "$b/docker-compose.yml"
  echo new > "$b/go2rtc.yaml"
  echo rotated > "$b/release.pub"
  echo v1.1.0 > "$b/VERSION"
  printf '#!/bin/sh\n' > "$b/init.sh"
  cp "$deploy/broker-image.sh" "$deploy/upgrade.sh" "$b/"
  for f in mosquitto.conf acl acl-discovery; do echo x > "$b/mosquitto/$f"; done
  chmod +x init.sh "$b/init.sh" ./*.sh "$b/"*.sh
  echo 0123456789abcdef0123456789abcdef > .update/active/txn
  echo casona > .update/active/project
  echo v1.0.0 > .update/active/from
  echo v1.1.0 > .update/active/to
  cd "$deploy"
}
mkdir -p "$tmp/run"
run() { CASONA_DIR=$dir CASONA_UPDATE_LIB=$deploy/images/installer/update.sh run=$tmp/run sh "$dir/.update/active/bundle/upgrade.sh" "$1"; }
status() { jq -e "$1" "$tmp/run/update.json" > /dev/null || fail "status: $(cat "$tmp/run/update.json")"; }

setup
run apply || fail "update failed"
[ "$(cat "$dir/installed")" = v1.1.0 ] || fail "not committed"
[ "$(cat "$dir/docker-compose.yml")" = new ] || fail "files not replaced"
[ "$(cat "$dir/release.pub")" = key ] || fail "pinned key replaced"
[ ! -e "$dir/.update/active" ] || fail "transaction left behind"
grep -q 'run --rm --no-deps --pull never -T core backup /data/pre-update-0123456789abcdef0123456789abcdef.db' "$tmp/log" ||
  fail "no backup taken"
awk '/stop core/ && !s {s = NR} /core backup/ && !b {b = NR} END {exit !(s && b && s < b)}' "$tmp/log" ||
  fail "core not stopped before the backup"
status '.result == "updated" and .to == "v1.1.0"'

setup
printf 'core\nmosquitto\ntapo\n' > "$dir/services"
printf 'core\nmosquitto\n' > "$dir/running"
mkdir -p "$dir/integrations/.removed"
touch "$dir/integrations/.removed/tapo"
cp built-in.sh "$dir/.update/active/bundle/"
run apply || fail "update with a removed built-in failed"
grep -q 'up -d --no-build --pull never --wait --wait-timeout 180 --scale tapo=0' "$tmp/log" || fail "removed built-in started"
status '.result == "updated"'

setup
touch "$tmp/up-fails"
if run apply; then fail "failed start reported as success"; fi
[ "$(cat "$dir/installed")" = v1.0.0 ] || fail "failed version committed"
[ "$(cat "$dir/docker-compose.yml")" = old ] && [ "$(cat "$dir/go2rtc.yaml")" = old ] || fail "files not restored"
grep -q 'core rollback /data/pre-update-0123456789abcdef0123456789abcdef.db' "$tmp/log" || fail "database not rolled back"
grep -q 'tar -C /m -xpf /p/mosquitto.tar' "$tmp/log" || fail "broker files not restored"
[ "$(cut -d ' ' -f 1 "$dir/.update/failed")" = v1.1.0 ] || fail "failed version not recorded"
status '.result == "rolled_back" and .code == "start_failed" and .stage == "done"'

setup
echo backup > "$dir/.update/active/stage"
run recover
[ "$(cat "$dir/docker-compose.yml")" = old ] && [ ! -e "$dir/.update/active" ] || fail "interrupted backup not cleared"
status '.result == "failed" and .code == "interrupted"'
! grep -q 'core rollback' "$tmp/log" || fail "rolled back without a swap"

setup
mkdir "$dir/.update/active/previous"
cp -R "$dir/LICENSES" "$dir/"*.sh "$dir/"*.yaml "$dir/docker-compose.yml" "$dir/VERSION" "$dir/.update/active/previous/"
cp "$dir/services" "$dir/.update/active/previous/services"
touch "$dir/.update/active/previous/mosquitto.tar"
echo new > "$dir/docker-compose.yml"
echo restart > "$dir/.update/active/stage"
run recover || true
[ "$(cat "$dir/docker-compose.yml")" = old ] || fail "interrupted swap not rolled back"
status '.result == "rolled_back" and .code == "interrupted"'

setup
mkdir "$dir/.update/active/previous"
cp -R "$dir/LICENSES" "$dir/"*.sh "$dir/"*.yaml "$dir/docker-compose.yml" "$dir/VERSION" "$dir/.update/active/previous/"
cp "$dir/services" "$dir/.update/active/previous/services"
touch "$dir/.update/active/previous/mosquitto.tar" "$dir/.update/active/restored"
echo rollback > "$dir/.update/active/stage"
run recover || true
! grep -q 'core rollback' "$tmp/log" || fail "restored database rolled back twice"
status '.result == "rolled_back"'

setup
echo restart > "$dir/.update/active/stage"
echo v1.1.0 > "$dir/installed"
run recover
status '.result == "updated"'
echo ok
