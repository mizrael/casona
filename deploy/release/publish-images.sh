#!/bin/bash
set -euo pipefail
version=${GITHUB_REF_NAME:?}
[[ ${GITHUB_ACTIONS:-} == true && ${GITHUB_REF_PROTECTED:-} == true && $version =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] ||
  { echo "Expected a protected release tag in GitHub Actions" >&2; exit 1; }
while read -r service image id; do
  target=ghcr.io/mizrael/${image##*/}
  docker tag "$id" "$target:$version"
  digest=$(docker push "$target:$version" | awk '/: digest: sha256:/ { print $3 }')
  [[ $digest =~ ^sha256:[a-f0-9]{64}$ ]] || { echo "Missing digest for $service" >&2; exit 1; }
  printf '%s: %s@%s\n' "$service" "$target" "$digest"
done < "$RUNNER_TEMP/checked-images" > "$RUNNER_TEMP/images.yml"
deploy/release/package.sh "$version" "$RUNNER_TEMP/images.yml" "$RUNNER_TEMP/bundle"
