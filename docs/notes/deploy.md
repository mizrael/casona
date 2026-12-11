# Deploy

- TLS: `/data/tls/cert.pem` + `key.pem` if present (enables HSTS), otherwise `selfsigned-*.pem` generated once with rcgen.
- rustls uses aws-lc-rs: ring is deprecated in rustls 0.23.
- Image: static musl build on `distroless/static:nonroot`, uid 65532; `/data` is pre-owned so the named volume is writable.
- First admin: `echo "<password>" | docker compose run --rm -T core user add <name> --admin`.
- Backup: `docker compose exec core /casona backup /data/backup.db` (`VACUUM INTO`, refuses to overwrite).
- MQTT: `deploy/init.sh` once; core reads `CASONA_MQTT_HOST` and the secrets `mqtt_core_password` and `master_key`. Without `CASONA_MQTT_HOST` plugins are disabled.
- `TZ` (IANA name, default UTC) sets the zone for automation times.
- Image builds from the repo root (`docker build -f core/Dockerfile .`): a node stage builds `web/` into `/web`.
