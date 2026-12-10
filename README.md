# casona

Self-hosted home automation hub: Rust core, Vue UI, MQTT plugins.

## Run

```sh
cd deploy
./init.sh
echo "<admin password>" | docker compose run --rm -T core user add admin --admin
docker compose up -d
```

Approve a plugin by creating its MQTT user, then start it with its profile:

```sh
./mqtt-user.sh esphome
docker compose kill -s HUP mosquitto
docker compose --profile esphome up -d
```

Add an ESPHome node with `POST /api/v1/plugins/esphome/setup` and `{"data": {"host": "...", "encryption_key": "..."}}`.

Core listens on https://localhost:8443 (self-signed until you put `cert.pem` and `key.pem` in `/data/tls`). API: `/api/v1`, spec at `/api/v1/openapi.json`.

## Develop

```sh
cd core
cargo test
```

Plugins: `pip install -e "plugins/sdk-python[test]" -e "plugins/esphome[test]"`, then `pytest` in each package. A simulated ESPHome node: `SIM_NODE_KEY=<base64 key> docker compose -f docker-compose.yml -f docker-compose.dev.yml --profile esphome up -d`.
