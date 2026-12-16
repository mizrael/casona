#!/bin/bash
set -euo pipefail
version=${GITHUB_REF_NAME:?}
[[ ${GITHUB_ACTIONS:-} == true && ${GITHUB_REF_PROTECTED:-} == true && $version =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]
export CASONA_REVISION=${GITHUB_SHA:?}
docker compose -f deploy/docker-compose.yml build
docker compose -f deploy/docker-compose.yml config --format json |
  jq -er '.services | to_entries[] | [.key, .value.image] | @tsv' > "$RUNNER_TEMP/services"
while read -r _ image; do
  "$GRYPE" "$image" -q --only-fixed --fail-on high -c .github/grype-allowlist.yaml
done < "$RUNNER_TEMP/services"
while read -r service image; do
  target=ghcr.io/mizrael/${image##*/}
  docker tag "$image" "$target:$version"
  digest=$(docker push "$target:$version" | awk '/: digest: sha256:/ { print $3 }')
  [[ $digest =~ ^sha256:[a-f0-9]{64}$ ]]
  printf '%s: %s@%s\n' "$service" "$target" "$digest"
done < "$RUNNER_TEMP/services" > "$RUNNER_TEMP/images.yml"
deploy/release/package.sh "$version" "$RUNNER_TEMP/images.yml" "$RUNNER_TEMP/bundle"
