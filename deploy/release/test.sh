#!/bin/bash
set -euo pipefail
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
lock=$tmp/images.json
export CASONA_REVISION=0123456789abcdef0123456789abcdef01234567
docker compose -f deploy/docker-compose.yml config --format json |
  jq '.services | map_values("ghcr.io/mizrael/" + (.image | split("/") | last) + "@sha256:" + ("a" * 64))' > "$lock"
if CASONA_REVISION=main deploy/release/package.sh v1.2.3 "$lock" "$tmp/unpinned" 2>/dev/null; then
  echo "Accepted an unpinned source revision" >&2
  exit 1
fi
deploy/release/package.sh v1.2.3 "$lock" "$tmp/bundle"
docker compose -f "$tmp/bundle/docker-compose.yml" config --format json |
  jq -e --slurpfile lock "$lock" '
    .name == "casona" and
    (.services | length == 12) and
    (.services | to_entries | all(
      .value.image == $lock[0][.key] and
      .value.platform == "linux/amd64" and
      .value.read_only and
      (.value | has("build") or has("pull_policy") | not)
    )) and
    .services.discovery.network_mode == "host" and
    .services.mosquitto.ports[0].host_ip == "127.0.0.1" and
    (.services.tapo.mem_limit | tonumber) == 402653184 and
    (.services.core.tmpfs | any(startswith("/data/setup:"))) and
    .services.installer.network_mode == "none" and
    .services.scanner.network_mode == "none" and
    (.services["scanner-db"].networks | keys) == ["scan"] and
    (.services.core.volumes | any(.source == "installer" and .read_only)) and
    ([.services[] | .volumes[]? | select(.source == "installer")] | length) == 2 and
    .services.core.healthcheck.test == ["CMD", "/casona", "health"] and
    (.services.installer.volumes | any(.target | endswith("/.update")))
  ' >/dev/null
for script in integration integration-check integration-scan integration-policy installer-ops upgrade; do test -x "$tmp/bundle/$script.sh"; done
(cd "$tmp/bundle" && ./broker-image.sh) | grep -Fx "$(jq -r .mosquitto "$lock")"
jq 'del(.core)' "$lock" > "$tmp/missing.json"
if deploy/release/package.sh v1.2.3 "$tmp/missing.json" "$tmp/incomplete" 2>/dev/null; then
  echo "Accepted an incomplete image lock" >&2
  exit 1
fi
notes=$PWD/deploy/release/notes.sh
for file in LICENSES/{GPL-3.0-or-later,Apache-2.0}.txt deploy/release/notices/*.txt; do
  cmp "$file" "$tmp/bundle/LICENSES/${file##*/}"
done
grep -Fxq "Source: https://github.com/mizrael/casona/archive/$CASONA_REVISION.tar.gz" "$tmp/bundle/LICENSES/SOURCES.txt"
(
  cd "$tmp"
  tar -czf casona.tar.gz bundle
  "$notes" v1.2.3 > notes.md
  grep '^(' notes.md > bootstrap.sh
  sh -n bootstrap.sh
  grep -Fq "$(openssl dgst -sha256 -r casona.tar.gz | cut -d ' ' -f 1)" bootstrap.sh
  grep -Fq '/releases/download/v1.2.3/casona.tar.gz' bootstrap.sh
)
