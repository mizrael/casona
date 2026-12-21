#!/bin/bash
set -euo pipefail
version=${1:?version}
images=${2:?image lock}
out=${3:?output directory}
revision=${CASONA_REVISION:?source commit required}
[[ $version =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || exit 1
[[ $revision =~ ^[0-9a-f]{40}$ ]] || { echo "Expected a full source commit" >&2; exit 1; }
mkdir "$out" "$out/mosquitto" "$out/LICENSES"
cp deploy/{init.sh,mqtt-user.sh,integration.sh,integration-check.sh,integration-scan.sh,integration-policy.sh,installer-ops.sh,built-in.sh,broker-image.sh,upgrade.sh,go2rtc.yaml} deploy/release/install.sh "$out"
cp deploy/mosquitto/{mosquitto.conf,acl,acl-discovery} "$out/mosquitto"
cp LICENSES/{GPL-3.0-or-later,Apache-2.0}.txt \
  deploy/release/notices/{GPL-2.0-only,LGPL-2.1-or-later,MPL-2.0,THIRD-PARTY}.txt "$out/LICENSES"
cat > "$out/LICENSES/SOURCES.txt" <<EOF
Casona $version
Source: https://github.com/mizrael/casona/archive/$revision.tar.gz
Build and installation instructions: https://github.com/mizrael/casona/blob/$revision/README.md

Casona code, documentation and deployment tools: GPL-3.0-or-later.
Apache-2.0 exceptions: plugins/sdk-python/, plugins/sdk-node/,
docs/contract/*.json and web/openapi.json.

Build files: core/Dockerfile, plugins/*/Dockerfile, deploy/images/*/Dockerfile
and deploy/release/. See docker-compose.yml for image digests.
THIRD-PARTY.txt lists selected notices and source references. Third-party
terms still apply. The Casona archive is not a complete source for the images.
EOF
printf '%s\n' "$version" > "$out/VERSION"
IMAGES="$images" yq '
  explode(.) | del(.x-hardened, .x-plugin, .x-scanner) |
  .name = "casona" |
  .services |= with_entries(
    .value.image = load(strenv(IMAGES))[.key] |
    .value.platform = "linux/amd64" |
    del(.value.build, .value.pull_policy)
  )
' deploy/docker-compose.yml > "$out/docker-compose.yml"
yq -e '(.services | length == 12) and
  ([.services[].image | select(tag == "!!str" and test("^ghcr.io/mizrael/casona-[a-z0-9-]+@sha256:[a-f0-9]{64}$"))] | length == 12)
' "$out/docker-compose.yml" >/dev/null
