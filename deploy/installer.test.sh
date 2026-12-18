#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")"
deploy=$PWD
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/run" "$tmp/dir/integrations/.receipts"
for tool in timeout flock; do
  if ! command -v "$tool" > /dev/null; then
    cat > "$tmp/bin/$tool" <<'SH'
#!/bin/sh
[ "$1" = -n ] && shift
case "$1" in [0-9]*) shift ;; esac
[ $# -eq 0 ] || exec "$@"
SH
    chmod +x "$tmp/bin/$tool"
  fi
done
cat > "$tmp/bin/docker" <<'SH'
#!/bin/sh
case "$1:$2" in
  inspect:--type) cat "$FAKE_INSPECT" ;;
  image:inspect) cat "$FAKE_VOLUMES" ;;
  compose:*) exit 0 ;;
  *) exit 1 ;;
esac
SH
chmod +x "$tmp/bin/docker"
export PATH="$tmp/bin:$PATH"
fail() { echo "FAIL: $*" >&2; exit 1; }

secret=/srv/casona/secrets/mqtt_demo_password
container() {
  jq -n --arg secret "$secret" '[{
    Image: "sha256:1",
    Config: {User: "1001:1001", Labels: {"com.docker.compose.project": "casona", "com.docker.compose.service": "demo"}},
    HostConfig: {Privileged: false, CapAdd: null, CapDrop: ["ALL"], ReadonlyRootfs: true,
      SecurityOpt: ["no-new-privileges:true"], NanoCpus: 500000000, Memory: 402653184, PidsLimit: 128,
      NetworkMode: "casona_bus", Binds: null, Devices: null, PortBindings: {}, PidMode: "", UTSMode: "",
      UsernsMode: "", IpcMode: "private", CgroupnsMode: "private"},
    NetworkSettings: {Networks: {casona_bus: {}}},
    Mounts: [{Type: "bind", Source: $secret, Destination: "/run/secrets/mqtt_password", RW: false}]
  }] | .[0] |= ('"$1"')'
}
policy() {
  container "$1" > "$tmp/inspect.json"
  printf '%s\n' "${2:-null}" > "$tmp/volumes.json"
  FAKE_INSPECT=$tmp/inspect.json FAKE_VOLUMES=$tmp/volumes.json ./integration-policy.sh demo c1 2>&1
}
[ -z "$(policy .)" ] || fail "hardened container refused"
[ "$(policy . '{"/data":{}}')" = error=image_volumes ] || fail "image volume accepted"
for change in \
  '.HostConfig.Privileged = true' \
  '.HostConfig.CapAdd = ["NET_ADMIN"]' \
  '.HostConfig.ReadonlyRootfs = false' \
  '.Config.User = "0:0"' \
  '.Config.User = ""' \
  '.HostConfig.Memory = 0' \
  '.HostConfig.NetworkMode = "host"' \
  '.NetworkSettings.Networks += {casona_video: {}}' \
  '.HostConfig.PidMode = "host"' \
  '.HostConfig.Devices = [{}]' \
  '.Mounts += [{Type: "bind", Source: "/", Destination: "/host", RW: true}]' \
  '.Mounts[0].RW = true' \
  '.Mounts[0].Source = "/srv/casona/secrets/master_key"' \
  '.Config.Labels["com.docker.compose.service"] = "other"'; do
  [ "$(policy "$change" || true)" = error=policy_failed ] || fail "accepted: $change"
done

cat > "$tmp/dir/integration.sh" <<'SH'
#!/bin/sh
case "$(cat "$2")" in
  ok) printf '{"services":{"demo":{"image":"ghcr.io/example/demo@sha256:%s"}}}\n' "$(printf 'b%.0s' $(seq 64))" ;;
  unpinned) echo error=image >&2; exit 1 ;;
  extra) echo error=key:privileged >&2; exit 1 ;;
  *) echo "something odd" >&2; exit 1 ;;
esac
SH
cat > "$tmp/dir/installer-ops.sh" <<'SH'
#!/bin/sh
echo '{"receipt":"0123456789abcdef0123456789abcdef","id":"demo","digest":"sha256:1","scan":"{\"v\":1}"}'
SH
chmod +x "$tmp/dir/integration.sh" "$tmp/dir/installer-ops.sh"
installed=ghcr.io/example/demo@sha256:$(printf 'a%.0s' {1..64})
printf '{"services":{"demo":{"image":"%s"}}}\n' "$installed" > "$tmp/dir/integrations/demo.yml"
request() {
  printf '%s %s %s\n%s' "$1" "$2" "${#3}" "$3" |
    CASONA_DIR=$tmp/dir INSTALLER_RUN=$tmp/run sh "$deploy/images/installer/handler.sh"
}
expect() {
  local got
  got=$(request "$1" "$2" "$3")
  [ "$got" = "$4" ] || fail "$1 $2: expected $4, got $got"
}
b64=$(printf 'b%.0s' {1..64})
expect check - ok '{"ok":true,"id":"demo","image":"ghcr.io/example/demo","digest":"sha256:'"$b64"'","installed":true,"compose":{"services":{"demo":{"image":"ghcr.io/example/demo@sha256:'"$b64"'"}}},"current_digest":"sha256:'"$(printf 'a%.0s' {1..64})"'"}'
expect check - unpinned '{"ok":false,"code":"not_pinned"}'
expect check - extra '{"ok":false,"code":"not_allowed"}'
expect check - odd '{"ok":false,"code":"internal"}'
expect check - '' '{"ok":false,"code":"invalid_file"}'
expect add nothex ok '{"ok":false,"code":"not_prepared"}'
expect remove ../etc '' '{"ok":false,"code":"not_installed"}'
expect remove other '' '{"ok":false,"code":"not_installed"}'
expect launch - '' '{"ok":false,"code":"internal"}'
expect add 0123456789abcdef0123456789abcdef ok '{"ok":false,"code":"not_prepared"}'
expect prepare add:other ok '{"ok":false,"code":"internal"}'
expect prepare add:demo ok '{"ok":true,"receipt":"0123456789abcdef0123456789abcdef","id":"demo","digest":"sha256:1","scan":"{\"v\":1}"}'
expect state - '' '{"ok":true,"installed":[{"id":"demo","digest":"sha256:'"$(printf 'a%.0s' {1..64})"'"}],"scanner":""}'
[ "$(printf 'check - 70000\n' | CASONA_DIR=$tmp/dir INSTALLER_RUN=$tmp/run sh images/installer/handler.sh)" = '{"ok":false,"code":"invalid_file"}' ] ||
  fail "oversized body accepted"
echo ok
