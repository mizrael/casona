#!/bin/sh
set -eu
cd "$(dirname "$0")"
umask 077
mkdir -p secrets
chmod 700 secrets
[ -s secrets/master_key ] || openssl rand -base64 32 | tr -d '\n' > secrets/master_key
chmod 644 secrets/master_key
[ -s secrets/go2rtc_password ] || openssl rand -hex 32 > secrets/go2rtc_password
chmod 644 secrets/go2rtc_password
for user in core discovery esphome mcp mysa resideo tapo; do
  ./mqtt-user.sh "$user"
done
case "$(uname -s)" in
  Darwin) ip=$(ipconfig getifaddr "$(route -n get default 2>/dev/null | awk '/interface:/ {print $2}')" 2>/dev/null || true) ;;
  *) ip=$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for (i = 1; i < NF; i++) if ($i == "src") print $(i + 1)}') ;;
esac
tmp=$(mktemp .env.XXXXXX)
if [ -e .env ]; then
  grep -v '^CASONA_HOST_IP=' .env > "$tmp" || [ $? -eq 1 ] || { rm -f "$tmp"; exit 1; }
fi
[ -n "$ip" ] && echo "CASONA_HOST_IP=$ip" >> "$tmp"
mv "$tmp" .env
echo "Host LAN IP: ${ip:-not found}; apply with: docker compose up -d core"
