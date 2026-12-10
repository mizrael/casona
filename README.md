# casona

Self-hosted home automation hub: Rust core, Vue UI, MQTT plugins.

## Run

```sh
cd deploy
echo "<admin password>" | docker compose run --rm -T core user add admin --admin
docker compose up -d
```

Core listens on https://localhost:8443 (self-signed until you put `cert.pem` and `key.pem` in `/data/tls`). API: `/api/v1`, spec at `/api/v1/openapi.json`.

## Develop

```sh
cd core
cargo test
```
