# Your home, your data, your control.

Casona is free and open source. It runs on your own hardware, without mandatory cloud accounts, subscriptions or external dependencies for core functionality.

Casona is a self-hosted home automation hub. Once installed, dashboards, automations and [ESPHome](docs/guides/esphome.md) device control work on your home network without internet access. Optional integrations such as [Mysa](docs/guides/mysa.md) and [Resideo](docs/guides/resideo.md) use vendor accounts and cloud services. See the [setup guides](docs/guides/README.md).

## Install

On a **fresh host**, copy the single command from a [published release](https://github.com/mizrael/casona/releases). If none is listed, use the source build below. The command checks that version's archive SHA-256 before running it. It pulls nine digest-pinned images from GHCR; no checkout, compiler or registry login.

Use Linux x86-64 or Docker Desktop for Mac with Linux/amd64 support and host networking enabled. Install Docker with Compose v2.24+ and have `sh`, `curl`, `tar`, `openssl` and `nc` on the host. Allow space for images and at least 1 GiB for data. Keep TCP 8443 on a trusted LAN and 1884 on loopback; don't forward either port.

1. Open the printed URL and compare the browser certificate's SHA-256 fingerprint with the terminal before entering anything.
2. Choose **Create admin** or **Restore from backup**. Both use the terminal setup code. Restore takes an encrypted `.casona` file and its passphrase. Review the contents, restore and sign in with a restored account. No new admin required.
3. For a new home, sign in and set up a Secure address or skip it. Review discovered devices or choose **Add manually**. Docker Desktop may not see LAN multicast.

Rerun the same command to see the URL and current setup code. It won't reset or upgrade an existing install. Keep `~/.local/share/casona` private and preserve the Docker volumes. [Release and recovery details](docs/notes/deploy.md).

## Run from source

```sh
cd deploy
./init.sh
docker compose up -d
docker compose exec core /casona setup-code
```

Open https://localhost:8443 and create the admin, or restore a settings backup, with that one-time setup code (or `echo "<admin password>" | docker compose run --rm -T core user add admin --admin`).

The built-in plugins and the `discovery` container start with the stack. Found devices show on the Plugins screen; or add an ESPHome node with `POST /api/v1/plugins/esphome/setup` and `{"data": {"host": "...", "encryption_key": "..."}}`. Mysa thermostats are added from the Plugins screen with the Mysa app's email and password. After upgrading, run `./init.sh` again to create users for new built-in plugins, then `docker compose kill -s HUP mosquitto`.

**Direct commands:** hold the dashboard microphone to speak, or type when speech is offline. English and Italian recognition are independent of the interface language. A [provisioned LAN link to Homeserver](docs/notes/assistant.md) enables speech without entering an address or credentials.

Admins can use **Settings → System → Recognition → Test speech** to see the transcript and language without triggering commands or saving the recording.

Approve any other plugin by creating its MQTT user, then start it with its profile:

```sh
./mqtt-user.sh <plugin>
docker compose kill -s HUP mosquitto
docker compose --profile <plugin> up -d
```

Core serves the web UI and API on https://localhost:8443 (self-signed until you put `cert.pem` and `key.pem` in `/data/tls`). For a certificate the browser trusts, run `deploy/local-cert.sh` (needs `brew install mkcert`; add names or IPs used by other devices, and install `$(mkcert -CAROOT)/rootCA.pem` on phones; see [deploy notes](docs/notes/deploy.md)). API: `/api/v1`, spec at `/api/v1/openapi.json`.

## Licensing

Casona's own code, documentation and deployment tools are licensed under [GPL-3.0-or-later](LICENSES/GPL-3.0-or-later.txt) by default. This includes the core, web app and official integrations.

The following use [Apache-2.0](LICENSES/Apache-2.0.txt) instead:

- The [Python SDK](plugins/sdk-python/) and [Node.js SDK](plugins/sdk-node/).
- The shared plugin schemas in [`docs/contract/*.json`](docs/contract/) and the REST API specification in [`web/openapi.json`](web/openapi.json).

Third-party code and assets retain their own licenses and notices.

**Contributing:** You retain copyright in your contributions. Submit each change under the license of the component it affects. Sign off each commit with `git commit -s` to certify the [Developer Certificate of Origin 1.1](https://developercertificate.org/). Your sign-off name and email are public.

**Name and logo:** Clearly label independent forks and integrations. Don't use the Casona name or logo to imply official status or endorsement. This guidance doesn't limit your rights under the code licenses.

## Dependencies

A new third-party dependency must be maintained (release or commit in the last 12 months), have no open advisory, carry a known licence and be pinned exactly. A PR adding one shows that evidence in its description. Details: [docs/notes/dependencies.md](docs/notes/dependencies.md).

## Develop

```sh
cd core
cargo test
```

Web UI: `cd web && npm ci && npm run build`, served by core with `CASONA_WEB=web/dist` (types: `npm run gen` after `UPDATE_SCHEMAS=1 cargo test openapi`); checks: `npm run typecheck && npm run lint && npm test`.

Try everything locally: `deploy/dev-seed.sh` builds and starts core, Mosquitto, discovery, the esphome plugin and two simulated nodes, then seeds an admin (password in `deploy/secrets/admin_password`), one node with a room and an automation; the second node shows up as found. Stop with `docker compose -f docker-compose.yml -f docker-compose.dev.yml down` in `deploy/`.

Plugins (Python 3.15): `pip install --require-hashes -r plugins/<plugin>/requirements.txt && pip install --no-deps -e plugins/sdk-python -e "plugins/<plugin>" && pip install pytest pytest-asyncio`, then `pytest` in the package (`sdk-python`: `pip install -e "plugins/sdk-python[test]"`). Node plugins (`sdk-node`, `mysa`): `cd plugins && npm ci --ignore-scripts && npm run typecheck && npm run lint && npm test`. Simulated ESPHome nodes: `SIM_NODE_KEY=<base64 key> docker compose -f docker-compose.yml -f docker-compose.dev.yml up -d`.
