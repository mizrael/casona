#!/bin/bash
set -euo pipefail
version=${GITHUB_REF_NAME:?}
[[ ${GITHUB_ACTIONS:-} == true && ${GITHUB_REF_PROTECTED:-} == true && $version =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] ||
  { echo "Expected a protected release tag in GitHub Actions" >&2; exit 1; }
push() {
  local output status delay
  for delay in 15 45 0; do
    status=0
    output=$(docker push "$1" 2>&1) || status=$?
    printf '%s\n' "$output" >&2
    if ((status == 0)); then
      printf '%s\n' "$output"
      return
    fi
    if ((delay == 0)) || ! grep -qi 'denied' <<< "$output"; then
      echo "::error::Push of $1 failed with status $status" >&2
      return "$status"
    fi
    echo "::warning::Registry denied $1; retrying the same image in ${delay}s" >&2
    sleep "$delay"
  done
}
while read -r service image id; do
  target=ghcr.io/mizrael/${image##*/}
  echo "Publishing $service $id as $target:$version" >&2
  docker tag "$id" "$target:$version"
  digest=$(push "$target:$version" | awk '/: digest: sha256:/ { print $3 }')
  [[ $digest =~ ^sha256:[a-f0-9]{64}$ ]] || { echo "Missing digest for $service" >&2; exit 1; }
  printf '%s: %s@%s\n' "$service" "$target" "$digest"
done < "$RUNNER_TEMP/checked-images" > "$RUNNER_TEMP/images.yml"
deploy/release/package.sh "$version" "$RUNNER_TEMP/images.yml" "$RUNNER_TEMP/bundle"
