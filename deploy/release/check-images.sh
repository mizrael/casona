#!/bin/bash
set -euo pipefail
compose() { docker compose -f deploy/docker-compose.yml "$@"; }
compose build
compose config --format json |
  jq -er '.services | select(length == 12) | to_entries[] | [.key, .value.image] | @tsv' > "$RUNNER_TEMP/services"
while read -r service image; do
  id=$(docker image inspect --format '{{.Id}}' "$image")
  echo "::group::$service $id"
  options=(-q --only-fixed --fail-on high)
  if [[ $service != core ]]; then options+=(-c .github/grype-allowlist.yaml); fi
  report="$RUNNER_TEMP/$service.cdx.json"
  "$GRYPE" "docker:$id" "${options[@]}" -o table -o "cyclonedx-json=$report" < /dev/null
  jq -er '.components[] | [.name, .version, .purl, ([.licenses[]? | .license.id // .license.name // .expression] | join(", "))] | @tsv' "$report"
  if [[ $service == go2rtc ]]; then
    docker run --rm --pull never --network none --read-only --cap-drop ALL --entrypoint ffmpeg "$id" \
      -hide_banner -buildconf 2>&1 | tee "$RUNNER_TEMP/ffmpeg.txt"
    grep -q -- '--' "$RUNNER_TEMP/ffmpeg.txt" || { echo '::error::Missing FFmpeg build flags'; exit 1; }
    if grep -Fq -- '--enable-nonfree' "$RUNNER_TEMP/ffmpeg.txt"; then
      echo '::error::Non-redistributable FFmpeg build'
      exit 1
    fi
  fi
  echo '::endgroup::'
  printf '%s\t%s\t%s\n' "$service" "$image" "$id" >&3
done < "$RUNNER_TEMP/services" 3> "$RUNNER_TEMP/checked-images"
