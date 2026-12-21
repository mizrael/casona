#!/bin/sh
set -eu
cd "$(dirname "$0")"
umask 077
mkdir -p secrets .update
chmod 700 secrets .update
if [ -z "${CASONA_KEEP_HOST:-}" ]; then
  if [ -d secrets/voice ] && [ ! -w secrets/voice ]; then
    rmdir secrets/voice
  fi
  mkdir -p secrets/voice
  chmod 711 secrets/voice
  source_dir=${HOME:+"$HOME/.config/casona/whisper"}
  target=secrets/voice/whisper
  revision=
  if [ -d "$source_dir" ] || [ -d "$target" ]; then
    mkdir -p "$target"
    chmod 711 "$target"
    if [ -n "$source_dir" ] && [ -f "$source_dir/link.json" ]; then
      tmp=$(mktemp "$target/.link.XXXXXX")
      trap 'rm -f "$tmp"' EXIT
      cat "$source_dir/link.json" > "$tmp"
      digest=$(openssl dgst -sha256 -r "$tmp")
      revision=${digest%% *}
      image=$(./broker-image.sh)
      helper() {
        docker run --rm --pull never --network none --read-only --cap-drop ALL --security-opt no-new-privileges \
          --cpus 2 --memory 3g --entrypoint /bin/sh "$@"
      }
      helper --cap-add CHOWN -v "$PWD/$tmp:/link.json" "$image" -c 'chown 65532:65532 /link.json'
      helper --user 65532:65532 -v "$PWD/secrets/voice:/run/casona:ro" -i "$image" -se "/run/casona/whisper/${tmp##*/}" <<'SH'
test "$(stat -c %u:%g:%a "$1")" = 65532:65532:600
exec 3< "$1"
SH
      mv -f "$tmp" "$target/link.json"
      trap - EXIT
    else
      revision=missing
      rm -f "$target/link.json"
      echo "Whisper link missing; speech disabled" >&2
    fi
  fi
fi
[ -s secrets/master_key ] || openssl rand -base64 32 | tr -d '\n' > secrets/master_key
chmod 644 secrets/master_key
[ -s secrets/go2rtc_password ] || openssl rand -hex 32 > secrets/go2rtc_password
chmod 644 secrets/go2rtc_password
for user in core discovery esphome mcp mysa resideo tapo; do
  [ -e "integrations/.removed/$user" ] || ./mqtt-user.sh "$user"
done
mkdir -p integrations
[ -z "${CASONA_KEEP_HOST:-}" ] || exit 0
socket='' installer=''
if [ "$(docker info --format '{{.OperatingSystem}}' 2>/dev/null)" = "Docker Desktop" ]; then
  socket=/var/run/docker.sock installer=0:0
elif [ "$(uname -s)" = Linux ]; then
  if [ -n "${DOCKER_CONTEXT:-}" ] || [ -z "${DOCKER_HOST:-}" ]; then
    endpoint=$(docker context inspect --format '{{.Endpoints.docker.Host}}' 2>/dev/null || true)
  else
    endpoint=$DOCKER_HOST
  fi
  case "$endpoint" in unix:///*) socket=${endpoint#unix://} ;; esac
  if [ -n "$socket" ] && docker info --format '{{json .SecurityOptions}}' 2>/dev/null | grep -q rootless; then
    installer=0:0
  elif [ -S "$socket" ]; then
    installer="$(id -u):$(stat -c %g "$socket")"
  fi
fi
case "$(uname -s)" in
  Darwin) ip=$(ipconfig getifaddr "$(route -n get default 2>/dev/null | awk '/interface:/ {print $2}')" 2>/dev/null || true) ;;
  *) ip=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for (i = 1; i < NF; i++) if ($i == "src") print $(i + 1)}') ;;
esac
tmp=$(mktemp .env.XXXXXX)
if [ -e .env ]; then
  grep -Ev '^CASONA_(HOST_IP|WHISPER_REVISION|DIR|DOCKER_SOCK|INSTALLER_USER)=' .env > "$tmp" || [ $? -eq 1 ] || { rm -f "$tmp"; exit 1; }
fi
[ -z "$revision" ] || echo "CASONA_WHISPER_REVISION=$revision" >> "$tmp"
[ -n "$ip" ] && echo "CASONA_HOST_IP=$ip" >> "$tmp"
if [ -n "$installer" ]; then
  printf 'CASONA_DIR=%s\nCASONA_DOCKER_SOCK=%s\nCASONA_INSTALLER_USER=%s\n' "$PWD" "$socket" "$installer" >> "$tmp"
fi
mv "$tmp" .env
echo "Host LAN IP: ${ip:-not found}; apply with: docker compose up -d core"
