# Plugins

Wire format of the plugin contract. JSON Schemas for every message are in `docs/contract/`, generated from core's types (`UPDATE_SCHEMAS=1 cargo test contract` rewrites them).

## Topics

All under `hub/plugins/<plugin id>/`. QoS 1. The plugin id is the MQTT username; `core` is reserved.

| Topic | Dir | Payload |
|---|---|---|
| `manifest` (retained) | p→c | `{version, setup, events, oauth?: {portal}}`; `setup` and each `events.<name>` are JSON Schema 2020-12 |
| `status` (retained, LWT) | p→c | `online` or `offline` (plain text) |
| `setup` | c→p req | `{id, expires, data, context, callback}` → `form {schema, context}` \| `redirect {url, context}` \| `done {title, data}` \| `error {message}` |
| `start` | c→p req | `{id, expires, entry, data}` → `ok` \| `error` |
| `stop` | c→p req | `{id, expires, entry}` → `ok` \| `error` |
| `command` | c→p req | `{id, expires, entry, device, entity, name, data}` → `ok` \| `error` |
| `entry/update` | p→c req | `{id, expires, entry, data}` → `ok` after the SQLite commit |
| `devices` | p→c | `{entry, request?, devices: [{key, name, model?, manufacturer?, secrets?, entities: [{key, kind, name, unit?}]}]}` |
| `state` | p→c | `{entry, device, entity, state, available, request?}` (`device`, `entity` are keys) |
| `event` | p→c | `{entry, device?, entity?, name, data}` (keys); fired as `<plugin>.<name>`, core adds `device`/`entity` ids to `data` |
| `log` | p→c | `{level: info\|warning\|error, entry?, message}`; at most 1 KiB, `entry` must be the plugin's (see logs.md) |
| `reply/<request id>` | both | `{type: "ok"}`, `{type: "error", message}`, or the setup replies above |

- Requests set MQTT 5 response topic `hub/plugins/<id>/reply/<request id>`, correlation data = request id, and message expiry. `expires` is unix ms. Both sides subscribe to `reply/#` with no-local.
- Receivers drop expired requests and answer a repeated id with the cached reply.
- serde_json has `preserve_order`, so setup schemas keep the plugin's property order through core to the form; the generated `docs/contract` schemas follow struct field order.
- Messages carry keys, not ids; core derives ids from entry + keys, so ownership is "the entry belongs to the plugin in the topic".
- Entities arrive unavailable with `null` state; the plugin sends `state` for each.

## Kinds

| Kind | State | Commands |
|---|---|---|
| sensor | number or null | - |
| binary | bool or null | - |
| switch | bool or null | `turn_on {}`, `turn_off {}` |
| thermostat | `{current, heat_setpoint?, cool_setpoint?, mode, unit}` | `set_setpoints {heat?, cool?}`, `set_mode {mode}` |
| camera | null | - |
| button | null | `press {}` |

## Core decisions

- One actor task (`plugins.rs`) owns plugin, entry and pending-request state; the MQTT glue (`mqtt.rs`) only moves bytes, so the contract is tested without a broker.
- While a `start` is pending, only `devices`/`state` tagged with that start's id are buffered (max 4096, else the start fails) and applied after its `ok`; in `Idle` they are dropped. Failed or timed-out starts take the entry down and retry after 30 s (start is idempotent).
- Messages or events for an entry core doesn't know get a `stop` (one in flight per entry), so entries deleted while the plugin was offline are stopped when it speaks again.
- Device `available` is derived: true when any of its entities is available.
- Limits: 256 KiB MQTT packets (Mosquitto `max_packet_size`, advertised by core), 1024 devices x 256 entities per entry, 64 KiB entry data, request ids `[A-Za-z0-9_-]{1,64}`, `entry/update` expiry at most 1 h ahead. Plugin schemas compile with the linear-time `regex` engine.
- Plugin ids `core`, `state`, `device`, `command`, `plugin`, `user`, `discovery` are reserved so plugin events can't impersonate core event types.
- Mosquitto `use_username_as_clientid` stops one account evicting another's session.
- Every retained `online` restarts the plugin's entries; `offline`, an empty status or losing the broker marks them down.
- A command's request id is its `command.sent` event id; `state` carrying it gets that id as `cause` for 60 s.
- Core replies to `entry/update` on `hub/plugins/<topic plugin>/reply/<id>`, never on the request's response topic.
- `devices` `secrets`: only `stream` is read (see cameras.md); the rest is ignored.
- Entry data: AES-256-GCM, 12-byte random nonce prepended, `plugin\0entry id` as AAD so a row can't be swapped onto another entry or plugin. Master key: base64 of 32 bytes.
- `entry/update` ids are stored with the update in one transaction and purged after a day.
- Setup flows live in core memory (10 min, max 64, bound to the admin and the session or token that started them); each step's input is validated against the form that step returned; a failed step keeps the flow. The plugin's `context` never reaches the browser.
- `hub/events/<type>` is best-effort: the hub `try_send`s to the publisher and the publisher drops while disconnected; both log drop counts.

## Approval and deploy

- `deploy/init.sh` creates the master key and the MQTT users of core, discovery and the built-in plugins, which run in the default stack. For any other plugin, `deploy/mqtt-user.sh <plugin>` creates its user and password secret. That is the approval. Then `docker compose kill -s HUP mosquitto` to reload, and enable the plugin's compose profile.
- Secrets are 0644 inside a 0700 `deploy/secrets/`: compose bind-mounts them unchanged and containers run as other uids.
- Third-party plugins run under compose profiles, so an unapproved plugin (no secret file) is never started.
- ESPHome: `docker-compose.dev.yml` runs a simulated `host`-platform node (`plugins/esphome/dev/node.yaml`) with `SIM_NODE_KEY`.
- esphome maps sensor, binary_sensor, switch, light (on/off) and button; ESPHome `event` entities become `esphome.event {entity, event_type}`. Climate is not mapped yet.
- mysa: pymysa is REST-only, so the plugin polls one `/state/batch` per entry every 60 s (±10 %); failures back off to 15 min and mark entities unavailable after 3.
- mysa: a command replies `ok` only once the thermostat reports the new value (pymysa re-reads every 0.6 s for up to 8 s; one command at a time per account), else `error`. It calls pymysa's private `MysaDevice._set(..., wait=True)` because `set_mode` has no `wait`; the pin by hash keeps that stable, and the tests break if it changes.
- mysa: entry data is `{username, refresh_token, home}`; the password only reaches pymysa's SRP login during setup. A rotated refresh token is saved with `entry/update` from the poller, never inside `start` (its reply can't wait).
- mysa: only heating models pymysa maps (BB-V1-0, BB-V3-0); AC models and models without a mode map are skipped. Rejections reply with fixed text, never the cloud's response body. A token rotated before a failed `start` is still saved. Devices are listed on `start` only; a new thermostat shows after the next restart of the entry.
- mysa: logs carry exception types and HTTP status or AWS error codes only, never pymysa's messages (they can echo response bodies).
- mysa: `requirements.txt` pins pymysa and every dependency by hash (`pip-compile --generate-hashes` from `requirements.in`); the image installs it with `--require-hashes`.
- On a first start with the node unreachable the plugin replies `error` (core retries); after a successful connect, a lost node shows as unavailable entities.
- SDK: `hub.log(level, message, entry)` strips control characters and truncates to 256; `Problem(hub, entry)` logs `report()` only when the message changes and `clear()` (`Connected again`) only after a reported problem, and swallows publish errors. Plugins log on transitions, never per poll.
- Error and log texts are fixed, capitalized and secret-free: `Sign-in refused: …`, `Cannot reach …`, `… is rate-limiting requests; …` (HTTP 429 or AWS throttling), `Skipped N thermostats Casona does not support`. mysa logs a poll problem once 3 failures mark entities unavailable.
- SDK: requests run concurrently; the reply cache never evicts unexpired ids (replies `busy` when full); SIGTERM publishes retained `offline` before disconnecting.
- Migration 0002 is not reversible by image rollback; restore a backup taken before upgrading.
- resideo: a small httpx client for Resideo's v2 REST API (`RESIDEO_API` overrides the base URL for the dev fake). Setup takes the user's own consumer key and secret, replies `redirect` to `/oauth2/authorize`, then exchanges the code; entry data is `{key, secret, refresh_token}`.
- resideo: one lock per account around token refresh; a rotated refresh token is saved with `entry/update` before the new access token is used; a 401 refreshes once and retries. Polls `/v2/locations` every 120 s.
- resideo: commands send the device's full `changeableValues` with only the given fields changed (Resideo rejects partial bodies); `NoHold` becomes `TemporaryHold` so a setpoint sticks until the next schedule period. Setpoints are checked against the device's min/max and step (0.5 °C, 1 °F), modes against `allowedModes`; `EmergencyHeat` shows as `heat`.
- resideo: errors and logs carry the HTTP status or exception type only; request URLs carry `apikey` and are never logged.
- resideo: `docker-compose.dev.yml` runs `fake-resideo` (`plugins/resideo/dev/fake.py`, self-signed TLS, 60 s access tokens, rotating refresh tokens, consumer key `fake-consumer-key` / `fake-consumer-secret`, `GET /_log` shows posted bodies). Its sign-in page is `https://fake-resideo`, so the browser must map that name to `127.0.0.1:8446` (e.g. Chromium `--host-resolver-rules`).
