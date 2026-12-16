# Deploy

- TLS: `/data/tls/cert.pem` + `key.pem` if present (enables HSTS), otherwise `selfsigned-*.pem` generated once with rcgen. They are the SNI fallback (see [tls](tls.md)) and are read only at start: restart core after changing them.
- HSTS is never sent for `localhost`, `*.localhost` or IP hosts: a 1-year pin there would block going back to the self-signed cert, and RFC 6797 has UAs ignore it for IPs anyway.
- Trusted local cert: `COMPOSE_PROJECT_NAME=<project> deploy/local-cert.sh [--force] [names or IPs]` uses mkcert (`brew install mkcert`, or `go install filippo.io/mkcert@v1.4.4` without Xcode tools; `mkcert -install` asks for the sudo password to add its CA to the System keychain), streams the cert and key into core's `/data` through a throwaway `--volumes-from` container (key 0600, uid 65532), restarts core and checks core serves the new cert. It refuses to replace an existing `cert.pem` without `--force`. The CA key stays in `mkcert -CAROOT`.
- Phones and other machines: install `$(mkcert -CAROOT)/rootCA.pem` (iOS: AirDrop it, install the profile, then enable it in Settings > General > About > Certificate Trust Settings; Android: Settings > Security > Install a certificate > CA). Pass the name or IP they use, e.g. `local-cert.sh --force casona.local 192.168.1.10`. For a stack on another host, run the script there and trust that host's `rootCA.pem` on each client.
- rustls uses aws-lc-rs: ring is deprecated in rustls 0.23.
- Image: static musl build on `distroless/static:nonroot`, uid 65532; `/data` is pre-owned so the named volume is writable.
- First admin: open the web app and use the setup code from `docker compose logs core`, or `echo "<password>" | docker compose run --rm -T core user add <name> --admin`.
- Backup: settings export from the web app (see backup.md), or a full DB copy with `docker compose exec core /casona backup /data/backup.db` (`VACUUM INTO`, refuses to overwrite).
- Undo a restore: `docker compose stop core && docker compose run --rm core rollback /data/snapshots/pre-restore-<ms>.db && docker compose start core`.
- `deploy/init.sh` also writes the host's LAN IP to `deploy/.env` (`CASONA_HOST_IP`), the Secure address prefill; after the host's IP changes, rerun it and `docker compose up -d core` (a restart keeps the old environment).
- MQTT: `deploy/init.sh` once; core reads `CASONA_MQTT_HOST` and the secrets `mqtt_core_password` and `master_key`. Without `CASONA_MQTT_HOST` plugins are disabled.
- The plugin Compose anchor caps each service at 0.5 CPU, 384 MiB, 128 processes and two 5 MiB local logs. Mosquitto caps queued/inflight bytes per client at 8/4 MiB and restricts topic directions. See [plugin limits](plugins.md#sdk-performance).
- Only approve trusted plugins. Compose does not limit network bandwidth or vendor requests; require host egress controls before admitting untrusted images, regardless of SDK or language.
- [Speech](assistant.md): deployment supplies `~/.config/casona/whisper/link.json` (0700 directory, atomic 0600 file): `version` 1, `origin`, `ip`, `ca_pem` and `token` (32 random bytes, unpadded base64url). No private key or system trust changes.
- Normal deployment (`init.sh` then Compose up) stages a private copy under `secrets/voice` for core alone, checks UID 65532 can open it at `/run/casona/whisper/link.json`, and changes a nonsecret label so core reloads replacements. A missing link leaves the managed directory empty, disabling speech. Never-provisioned installs retain manual settings.
- `TZ` (IANA name, default UTC) sets the zone for automation times.
- Image builds from the repo root (`docker build -f core/Dockerfile .`): a node stage builds `web/` into `/web`.
- Migration 0007 turns free-text device rooms into `rooms` rows (case-insensitive dedupe, icon `other`); an older image can't read the new `device_labels`, so take a backup before upgrading.
