# Plugins

Wire format of the plugin contract. JSON Schemas for every message are in `docs/contract/`, generated from core's types (`UPDATE_SCHEMAS=1 cargo test contract` rewrites them).

## Topics

All under `hub/plugins/<plugin id>/`. QoS 1. The plugin id is the MQTT username; `core` is reserved.

| Topic | Dir | Payload |
|---|---|---|
| `manifest` (retained) | p→c | `{version, setup, events, oauth?: {portal}}`; `setup` and each `events.<name>` are JSON Schema 2020-12 |
| `status` (retained, LWT) | p→c | `online`, `offline` (clean shutdown), `crashed` (fatal error) or `lost` (LWT) (plain text) |
| `setup` | c→p req | `{id, expires, data, context, callback}` → `form {schema, context}` \| `redirect {url, context}` \| `done {title, data}` \| `error {message}` |
| `start` | c→p req | `{id, expires, entry, data}` → `ok` \| `error` |
| `stop` | c→p req | `{id, expires, entry}` → `ok` \| `error` |
| `command` | c→p req | `{id, expires, entry, device, entity, name, data}` → `ok` \| `error` |
| `entry/update` | p→c req | `{id, expires, entry, data}` → `ok` after the SQLite commit |
| `devices` | p→c | `{entry, request?, devices: [{key, name, model?, manufacturer?, secrets?, entities: [{key, kind, name, unit?, modes?, sources?, risky?}]}]}` |
| `state` | p→c | `{entry, device, entity, state, available, request?}` (`device`, `entity` are keys) |
| `event` | p→c | `{entry, device?, entity?, name, data}` (keys); fired as `<plugin>.<name>`, core adds `device`/`entity` ids to `data` |
| `log` | p→c | `{level: info\|warning\|error, entry?, device?, message, reason?, code?, details?}`; at most 6 KiB, `entry` must be the plugin's, `device` is a key (see logs.md) |
| `metrics` | p→c | Optional QoS 0, not retained, 30 s expiry, ≤1 KiB: `{interval_ms, sent_bytes, suppressed, peak, cpu_cores?, cpu_limit?, memory_bytes?, memory_limit?}`. No device or identity fields. |
| `reply/<request id>` | both | `{type: "ok"}`, `{type: "error", message, reason?, code?, details?}`, or the setup replies above |

- Requests set MQTT 5 response topic `hub/plugins/<id>/reply/<request id>`, correlation data = request id, and message expiry. `expires` is unix ms. Both sides subscribe to `reply/+` with no-local.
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
| dimmer | `{on: bool, brightness: 1–100}` or null | `turn_on {}`, `turn_off {}`, `set_brightness {brightness: 1–100}` |
| thermostat | `{current, heat_setpoint?, cool_setpoint?, mode, unit}` | `set_setpoints {heat?, cool?}`, `set_mode {mode}` |
| camera | null | - |
| button | null | `press {}` |
| media_player | `{status: playing \| idle, volume: 0–100, source?, title?}` or null | `play {source?}`, `stop {}`, `set_volume {volume: 0–100}` |

## Neon Clock (`mcp`)

- `sources` is required only for players: 0–8 unique nonblank strings, ≤256 bytes each. Core rejects unlisted stations and play with no stations.
- The certificate SHA-256 is the device key because the clock's MCP tools don't report a MAC. Compare its first eight digits before pairing. `aiohttp.Fingerprint` checks the full pin on each new HTTPS connection; the plugin never exchanges the physical code.
- One socket per entry. Poll `list_stations` and `get_status` every 3 s; publish changed metadata before state. `play_radio` takes a decimal index string after rechecking the list, or no argument to resume. The two requests are not atomic.
- `get_status` names a station only while playing. Retain the last observed source while idle unless the list changes. No source for ambiguous duplicate names. Guard `stop_audio` against casts. `set_volume` rounds to shared levels 1–10; 0 is not mute.

## Core decisions

- Kasa HS220 uses `tapo` with a `dimmer` entry. Only legacy XOR skips credentials. Check power before changing brightness because the legacy transition turns the light on. Confirm writes by readback; poll every 10 s.
- Tapo setup uses `x-tapo` and `title` on form schemas for localized guidance. Web owns the fixed TP-Link links and matches the plugin's refusal messages because the API returns only the message. A failed local handshake doesn't prove a bad password.

- One actor task (`plugins.rs`) owns plugin, entry and pending-request state; the MQTT glue (`mqtt.rs`) only moves bytes, so the contract is tested without a broker.
- While a `start` is pending, only `devices`/`state` tagged with that start's id are buffered (max 4096, else the start fails) and applied after its `ok`; in `Idle` they are dropped. Failed or timed-out starts take the entry down and retry after 30 s (start is idempotent).
- Messages or events for an entry core doesn't know get a `stop` (one in flight per entry), so entries deleted while the plugin was offline are stopped when it speaks again.
- Device `available` is derived: true when any of its entities is available.
- Thermostat `modes` is declared on the entity in `devices` (optional, thermostats only, 1-4 unique), not in `state`, so it survives a `null` state while the device is offline. Core refuses `set_mode` to an unlisted mode and setpoints the modes can't use (`heat` needs heat or auto, `cool` needs cool or auto) before the command reaches the plugin. mysa declares `off, heat`; resideo maps `SystemSwitchCapabilities` (`EmergencyHeat` counts as heat, and `set_mode heat` uses it when plain `Heat` isn't allowed); esphome maps no climate entities yet.
- Limits: 256 KiB MQTT packets (Mosquitto `max_packet_size`, advertised by core), 1024 devices x 256 entities per entry, 64 KiB entry data, request ids `[A-Za-z0-9_-]{1,64}`, `entry/update` expiry at most 1 h ahead. Plugin schemas compile with the linear-time `regex` engine.
- Before JSON, each plugin has separate data, request/reply and lifecycle budgets (burst/rate per second: 4608/256, 256/64, 12/1). Each class allows 4 MiB burst, 1 MiB/s. Data leaves 128 actor slots for control. Lost state invalidates the plugin's entries for a fresh start; lost discrete events cannot be reconstructed.
- Outbound requests are bounded at 256 pending per plugin, 1024 total. A saturated actor refuses commands rather than queuing them indefinitely. MQTT delivery remains QoS 1, not exactly once.
- Plugin ids `core`, `state`, `device`, `command`, `plugin`, `user`, `discovery`, `assistant` are reserved so plugins can't impersonate core events or logs.
- Set `risky: true` on an entity to require confirmation of spoken or typed assistant actions (e.g. the Tapo hub siren). No plugin-specific phrases.
- Mosquitto `use_username_as_clientid` stops one account evicting another's session.
- Turning an integration off (`disabled_plugins` table, loaded at startup) sends `stop` to each entry and never starts them; messages for its entries are dropped and re-`stop`ped like unknown ones, setup is refused and its flows dropped, `online()` hides it from Found. The container keeps running: core has no Docker access (the socket is root on the host).
- Device off is core-only (no contract change): the hub drops its state, `event` checks the snapshot, commands get `RequestError::Disabled` (API 409, automation step skipped, assistant skips it as a target). Turning it on restarts its entry once (skipped while a start is pending) because SDKs suppress repeated equal states.
- Every retained `online` restarts the plugin's entries; `offline`, an empty status or losing the broker marks them down.
- A command's request id is its `command.sent` event id; `state` carrying it gets that id as `cause` for 60 s.
- Core replies to `entry/update` on `hub/plugins/<topic plugin>/reply/<id>`, never on the request's response topic.
- `devices` `secrets`: only `stream` is read (see cameras.md); the rest is ignored.
- Entry data: AES-256-GCM, 12-byte random nonce prepended, `plugin\0entry id` as AAD so a row can't be swapped onto another entry or plugin. Master key: base64 of 32 bytes.
- `entry/update` ids are stored with the update in one transaction and purged after a day.
- Setup flows live in core memory (10 min, max 64, bound to the admin and the session or token that started them); each step's input is validated against the form that step returned; a failed step keeps the flow. The plugin's `context` never reaches the browser.
- `hub/events/<type>` is best-effort: the hub `try_send`s to the publisher and the publisher drops while disconnected; both log drop counts.

## SDK performance

- Every 30 s, rotate successful data payload bytes, suppressed states and peak queued publications; include private cgroup v2 usage where available. Counters describe the last interval, not network traffic or per-device cost.
- Core accepts bounded reports from online plugins on their own topic, outside the command queue. Missing reports expire after 60 s. Core counts validated state and event deliveries (including possible repeats), enqueued commands and ingress drops separately.

- Subscribe first. Use Python `polls` or Node `watch` for recurring reads, one loop per account or endpoint. Wait for each refresh to settle, back off failures with jitter, and keep protocol heartbeats and event subscriptions independent. Bundled-plugin checks reject direct MQTT clients and common timer loops.
- Both Hubs serialize per entry and suppress only consecutive equal background states including availability, after successful publish. Metadata clears the entry cache. Tagged snapshots and command confirmations always pass. Live changes during snapshot publication wait for the start reply; `fire` is never deduplicated.
- Per plugin: 64 running handlers, 256 pending data publications or 4 MiB. SDK logs report queue peaks, suppressed states, payload bytes and polling failures. An SDK cannot police a plugin's own sockets or timers.

## Approval and deploy

- `plugins/examples/hello` is the documented Hello World: Apache-2.0 so it can be copied, tested in the `plugins` CI job, outside the bundled-plugin glob and the default stack (own `compose.yml` profile).

- `deploy/init.sh` creates the master key and the MQTT users of core, discovery and the built-in plugins, which run in the default stack. For any other plugin, `deploy/mqtt-user.sh <plugin>` creates its user and password secret. That is the approval. Then `docker compose kill -s HUP mosquitto` to reload, and enable the plugin's compose profile. `deploy/integration.sh add|remove <id> <compose file>` wraps these steps; `remove` also deletes the broker user and secret. It refuses built-in service ids.
- `integration.sh add <url>`: HTTPS only (redirects too), no URL globbing, 64 KiB cut while streaming, 30 s. It pins the effective URL after redirects and the image repository in `integrations/<id>.trust`. The author is the first path segment on github.com, raw.githubusercontent.com, gitlab.com and codeberg.org, else the host; core uses the same rule. The publisher is the image repository's owner, with the registry unless it's ghcr.io, Docker Hub, quay.io, registry.gitlab.com or codeberg.org (Docker official images: `docker.io`). A new id prints the generated file and asks `Trust this website: <host>` then `Trust this author: <publisher>`, both yes; the record keeps the URL, host, author and publisher; a recorded one must match URL and repository (`source_changed`) and asks `Update <id>`. A stable link is needed for updates: one that redirects to a per-version file changes the effective URL.
- Every `add <url>` pulls and scans before starting. Not scanned, or any count above zero (critical, high, medium, low, fixable), prints one summary line, then up to 5 advisory ids with their URLs (https, ≤ 256 bytes, host without user info, else the id alone), and asks `Install anyway`. Package, version and id must match fixed patterns, else `?`. Without a terminal it refuses unless given `--trust` (new id) and `--accept-findings` (when the scan asks); no generic `--yes`.
- `installer-ops.sh prepare|commit|discard` is the unprompted path for the in-app installer, kept out of `integration.sh` so `add` never skips a question. `prepare` snapshots the file, checks it, pulls only a missing digest, scans and writes a single-use 10-minute receipt (op, id, file hash, image, local image ID, scan) in `integrations/.receipts`. `commit` claims the receipt with an atomic rename, rechecks all of it on a new snapshot, creates the container without starting it, verifies its image ID and starts it. `discard` and expiry remove the receipt, and the image only if `prepare` pulled it and no container uses it: with the containerd store, removing a digest reference also drops other tags of that image. `add <url>` uses the same three steps.
- `integration-scan.sh <image ID>`: `docker save | docker exec -i <scanner> casona-scan image` through FIFOs, so both exit statuses are checked without `pipefail` (dash has none), under one 600 s watchdog (macOS has no `timeout`). Docker preflight calls get 30 s each. Output must be one `v: 1` JSON line of at most 4 KiB, else `not_scanned` `failed`. Killing `docker exec` doesn't stop the process in the container, so `casona-scan` must enforce its own deadline. No running `scanner` service gives `not_scanned` `unavailable`; the scanner ships with #16.
- `integration-check.sh` is the one Compose check (CLI, in-app installer, providers). `integration.sh check <file>` prints `id=<id> image=<ref>`, `render <file>` the generated file; failures print `error=<code>`, the codes in `deploy/integration-check.sh`. The raw file must be ASCII without `$`, `\`, `!`, `&`, `*`, `include`, `extends` or `env_file`: escapes, tags, aliases and UTF-16 can spell those keys, and Compose reads host files for them before any structural check. Compose then parses it with no interpolation, an empty environment and an empty project directory; duplicate keys fail there.
- Only `image` (digest-pinned) and `environment` (≤ 32 literal strings, 4 KiB) come from the author. The template keys (profile, user `1001:1001`, `x-plugin` hardening and limits, `restart`, `bus`, the `mqtt_<id>_password` secret, `depends_on: [mosquitto]`) may appear only with the template's values, so no file sets `container_name`, `hostname` or aliases to answer as `mosquitto` on `bus`. Reserved ids: built-ins plus `core`, `state`, `device`, `command`, `plugin`, `user`, `discovery`, `assistant`, `installer`.
- Compose only runs the generated file, so nothing of the author's reaches the merge with `docker-compose.yml`. `up --no-deps` starts it from the approved private copy; `integrations/<id>.yml` keeps that copy for `remove <id>` and restarts, and nothing is refetched. Re-running `add <url>` upgrades and keeps the broker password; `remove` also deletes the `.trust` record. `remove` is idempotent, fails if the broker user can't be deleted and deletes the copy last, so a failed remove can be retried.
- Secrets are 0644 inside a 0700 `deploy/secrets/`: compose bind-mounts them unchanged and containers run as other uids.
- Third-party plugins run under compose profiles, so an unapproved plugin (no secret file) is never started.
- ESPHome: `docker-compose.dev.yml` runs a simulated `host`-platform node (`plugins/esphome/dev/node.yaml`) with `SIM_NODE_KEY`.
- esphome maps sensor, binary_sensor, switch, light (on/off) and button; ESPHome `event` entities become `esphome.event {entity, event_type}`. Climate is not mapped yet.
- mysa: TypeScript on `mysa-js-sdk` (exact pin, `plugins/package-lock.json`, `npm ci --ignore-scripts`; aws-crt ships prebuilt binaries). Maps BB-V1, BB-V2 (incl. Lite) and INF-V1; AC, ST and BB-V3 are skipped and logged by model.
- mysa: the SDK keeps the password for its lifetime and has no session API, so `auth.ts` sets its private `_cognitoUser`/`_cognitoUserSession` from the stored refresh token and replaces `_acquireFreshSession` with a refresh-only one (no password login ever). A test checks those internals exist; recheck them on every SDK bump.
- mysa: setup signs in with amazon-cognito-identity-js directly (per-session in-memory token storage), so the password never reaches the SDK. Entry data is `{username, refresh_token, home}`; a rotated token is saved with `entry/update`, never inside `start`.
- mysa: state comes from the SDK's live AWS IoT stream; REST `/devices/state` is read on start, after a command that wasn't confirmed live within 6 s, and every ~2 min only while a device has been silent for 5 min. 3 failed reads mark entities unavailable.
- mysa: a command replies `ok` once a live report or a REST read of that device carries the value (never the cached state), else `error`. The confirming report is published only tagged with the command id, so automation loop protection holds. One command at a time per account; the queue stays locked until the SDK call settles (it can't be cancelled), and a command that waited 9 s is refused.
- mysa: `close()` tears down the SDK's MQTT connection and keep-alive timers through its private fields, blocks reconnects and clears any keep-alive a late `startRealtimeUpdates` registers; the SDK has no public close.
- mysa: the SDK logger is silenced (its messages can carry device ids and raw errors); logs carry error class plus HTTP status or a known Cognito code only (others show as `other`); unexpected model strings show as `unknown`. Fixed texts: `Sign-in refused: set the connection up again` when the refresh token is refused (redo setup from the Integration page), `Cannot reach Mysa`, rate limiting, `Live updates from Mysa are unavailable; retrying`.
- On a first start with the node unreachable the plugin replies `error` (core retries); after a successful connect, a lost node shows as unavailable entities.
- SDK: `PluginError(message, reason, code, details)` and `hub.log(..., device=, reason=, code=, details=)` send the failure fields; both SDKs drop secret-looking keys from `details` and unknown reasons before sending. LWT is `lost`; a fatal error publishes `crashed` (Python: the receive loop raised; Node: `uncaughtException`). Plugins put only hosts, HTTP statuses, error class names and allowed values in details; mysa adds the setup email so core can show it masked.
- SDK: `hub.log(level, message, entry)` strips control characters and truncates to 256; `Problem(hub, entry)` logs `report()` only when the message changes and `clear()` (`Connected again`) only after a reported problem, and swallows publish errors. Plugins log on transitions, never per poll. The Node SDK mirrors this (see sdk-node.md).
- Error and log texts are fixed, capitalized and secret-free: `Sign-in refused: …`, `Cannot reach …`, `… is rate-limiting requests; …` (HTTP 429 or AWS throttling), `Skipped N thermostats Casona does not support (models)`. mysa logs a refresh problem once 3 failures mark entities unavailable.
- SDK: requests run concurrently; the reply cache never evicts unexpired ids (replies `busy` when full); SIGTERM publishes retained `offline` before disconnecting.
- Migration 0002 is not reversible by image rollback; restore a backup taken before upgrading.
- resideo: an httpx client for the Resideo Connect app's own cloud (`api.ha.resideo.com`, Auth0 at `login.resideo.com` with the app's public client id and APIM key; `RESIDEO_LOGIN`/`RESIDEO_API` override both for the dev fake). Unofficial: hosts and keys are constants; update them if Resideo moves them. Protocol learned from sfcodes/ha-resideo (MIT) and cantcodewontcode/homebridge-resideo-connect (Apache-2.0); no code copied.
- resideo: setup is a method pick (email+password, browser, refresh token), then one form. The password goes only to Auth0's classic login (scripted, PKCE) and is never stored. The browser path uses the app's registered https callback, so the code is in the landing page's address bar; the paste must be that exact callback URL with one `code` and a `state` matching the flow's. Entry data is `{refresh_token}`; old `{key, secret, ...}` entries are refused with `set the connection up again`.
- resideo: web shows the method pick with `Choice` and links `x-sign-in` only if it is `/authorize` on `https://login.resideo.com` (or the dev fake) with one `redirect_uri`, its own callback. The three "sign in with your browser" refusals send the user back to the pick with the browser first.
- resideo: one lock per account around token refresh (Auth0 rotates refresh tokens with reuse detection); a rotated token is saved with `entry/update` before the new access token is used (5 s cap, since `start` can't wait on it); a 401 refreshes once and retries. Poll each thermostat's v2 shadow every 120 s, the v1 account list every 15th poll, configuration once per thermostat. Back off failed polls up to 16 min, honoring `Retry-After`.
- resideo: the wire is always whole °F, whatever `TemperatureUnits` says; `C` thermostats show °C (current to 0.1, setpoints to 0.5) and setpoints go out rounded half-up to whole °F, moved one °F further when that would leave the setpoint unchanged. Writes are `PUT v1 .../{heatSetpoint,coolSetpoint,systemSwitch}` with `ChannelId`, answered `202`; Casona publishes the intent and reads the shadow back 8 s later. Holds: `TemporaryHold` while the schedule is on and no permanent hold is set, else `PermanentHold`.
- resideo: errors and logs carry the HTTP status or exception type only, never tokens, codes, the email or the password.
- resideo: `docker-compose.dev.yml` runs `fake-resideo` (`plugins/resideo/dev/fake.py`, self-signed TLS, 60 s access tokens, rotating refresh tokens, login `fake@example.com` / `fake-password`, `captcha@example.com` gets a CAPTCHA, `GET /_log` shows writes). Its browser sign-in page is `https://fake-resideo`, so the browser must map that name to `127.0.0.1:8446` (e.g. Chromium `--host-resolver-rules`).
- tapo plugs and hubs: python-kasa over the local protocol. Setup sends `discover_single` (3 s) to tell cameras, plugs and hubs apart, then signs in with the TP-Link email and password. Entry data is `{kind, host, config}`, where `config` is kasa's `DeviceConfig` reduced to `host`, `timeout`, `connection_type`, `credentials_hash`. The KLAP hash is not reversible; the AES (older firmware) and SSL-AES (H200) hashes are base64 email and password, which those transports need to reconnect. Kept anyway (owner's H200), only in encrypted entry data, like the camera password. Start pins `host` to the entry's.
- tapo plugs and hubs: mapping is by kasa feature id (`state`, `alarm`, `current_consumption`, `consumption_today`, `temperature`, `humidity`, `is_open`, `motion_detected`, `battery_level`, `battery_low`). Strip outlets and hub children are devices keyed by kasa `device_id`; the top device keyed by MAC (matches found cards) only if it maps something, so a P300 strip shows only its outlets. Children with nothing mapped are logged once by model.
- Optional `parent` is the key of a root device in the same inventory. Core publishes its entry-scoped device id. Tapo sets it only for children of a published hub; update core before the plugin because older cores reject unknown fields.
- Hub camera children expose a `camera` entity (see [cameras](cameras.md)) and only reported battery readings. Require explicit `online` plus library availability; `configured` isn't connectivity, and camera `state` is a privacy mask rather than power.
- tapo plugs and hubs: plugs poll every 10 s, hubs every 2 s with `update(update_children=False)` (hub info and child list in one request). Motion is a rising edge of `detected`; button and contact events come from each S200/T110 child's `get_trigger_logs` (one request each per poll, 5 s each, 15 s per cycle), baselined on a child's first read so old entries never fire; the cursor advances per published event, so a failed publish retries it. Start doesn't wait for trigger logs (core's start budget is 30 s). Only changed states are sent; devices and states are committed and snapshotted under one lock.
- tapo plugs and hubs: kasa swallows errors after the first update and retries each module query, so any failed update drops the device and reconnects once (a fresh connect raises the real `AuthenticationError`); then entities go unavailable and retries back off 5-60 s. An MQTT publish failure isn't a device failure: the plugin's reconnect republishes `online`, so core restarts entries and gets a fresh snapshot; a start whose poll task died restarts it. Stop and commands share the device lock, so no write goes out after `stop` returns. Low battery logs `Battery low` per device on the rising edge.
- In-app install: core fetches and `check`s, refuses `has_connections` (the id has entries or is online, so another image can't receive those accounts' decrypted data), the admin trusts the author, then `prepare` (pull, scan, receipt), findings or not scanned ask, then `add`. Core stores the effective URL, image repository, author, publisher, admin and time in `installed_plugins`; the app has one toggle for the website and one for the image publisher (the code comes from the image), and core refuses an install without both (`trust_site`, `trust_author`); updates must match both (`source_changed`) and don't ask for trust again. Trust records stay out of the settings export.
- Uninstall: installer `remove` first (nothing in core changes if it fails), then one transaction deletes the plugin's entries its `installed_plugins` row and its off switch, the actor drops the entries, publishes empty retained `manifest` and `status` and forgets the plugin; empty `manifest`/`status` for an unknown plugin are ignored, so the clearing doesn't re-add it. Dashboards and automations are left as they are.

