#!/bin/bash
set -euo pipefail
version=${1:?version}
images=${2:?image lock}
out=${3:?output directory}
[[ $version =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
mkdir "$out" "$out/mosquitto"
cp deploy/{init.sh,mqtt-user.sh,broker-image.sh,go2rtc.yaml} deploy/release/install.sh "$out"
cp deploy/mosquitto/{mosquitto.conf,acl,acl-discovery} "$out/mosquitto"
printf '%s\n' "$version" > "$out/VERSION"
IMAGES="$images" yq '
  explode(.) | del(.x-hardened, .x-plugin) |
  .name = "casona" |
  .services |= with_entries(
    .value.image = load(strenv(IMAGES))[.key] |
    .value.platform = "linux/amd64" |
    del(.value.build, .value.pull_policy)
  )
' deploy/docker-compose.yml > "$out/docker-compose.yml"
yq -e '(.services | length == 9) and
  ([.services[].image | select(tag == "!!str" and test("^ghcr.io/mizrael/casona-[a-z0-9-]+@sha256:[a-f0-9]{64}$"))] | length == 9)
' "$out/docker-compose.yml" >/dev/null
