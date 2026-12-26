# Write your own integration

An integration (plugin) is a separate process that talks to Casona over MQTT 5. Casona asks it to set up connections, start and stop them and run commands; the plugin reports devices, states, events, logs and notifications. The [Python SDK](../../plugins/sdk-python/) handles the wire format, so a plugin is one class.

Start from the [Hello World example](../../plugins/examples/hello/): one virtual switch, about 60 lines.

## How it fits together

```mermaid
flowchart LR
  UI[Web app] -- REST --> Core
  Core -- setup / start / stop / command --> MQTT[(Mosquitto)]
  MQTT --> Plugin
  Plugin -- manifest / devices / state / event / log / notify --> MQTT
  MQTT --> Core
```

- The plugin id is its MQTT user name, for example `hello`. All topics are under `hub/plugins/<id>/`.
- An **entry**, called a *connection* in the app, is one device or vendor sign-in added through the setup wizard. Its data is stored encrypted and handed back on every `start`.
- A **device** has **entities**. Each entity has a kind, which fixes its state and commands.

The wire format and every limit: [plugin notes](../notes/plugins.md). JSON Schemas: [`docs/contract/`](../contract/).

## The plugin class

Subclass `casona_plugin.Plugin` and override what you need:

| Method | Called when | Return or raise |
|---|---|---|
| `setup(data, context, callback)` | The user submits a wizard step | `Done(title, data)` to create the entry, `Form(schema, context)` for another step, `Redirect(url, context)` for a sign-in page |
| `start(entry, data, request)` | The entry starts, and after every reconnect | Publish devices and states, tagged with `request`. If `data` differs from the running entry's, replace that session. |
| `stop(entry)` | The entry is removed, updated or stopped | Release its resources. Finish any pending `update_entry` first, and send none after returning. |
| `command(entry, device, entity, name, data, request)` | Someone uses a control or an automation runs | Do it, publish the new state tagged with `request` |

Raise `PluginError("Fixed message")` to refuse; the user sees the message. Keep messages short, fixed and free of secrets.

Then call `asyncio.run(run(MyPlugin(), "myid"))`. `run` connects with `CASONA_MQTT_HOST`, `CASONA_MQTT_PORT` and the password in `CASONA_MQTT_PASSWORD_FILE`, announces the manifest and reconnects on its own.

## Manifest

```python
manifest = {
    "version": "0.1.0",
    "setup": {...},   # JSON Schema of the first wizard form
    "events": {...},  # event name -> JSON Schema of its data
    "author": "Ada Rivers",                  # optional
    "license": "MIT",                        # optional
    "homepage": "https://example.com/acme",  # optional
}
```

The web app draws the form from the schema, keeping property order. Use `title` for labels.

`author`, `license` and `homepage` appear on the integration's **Info** page:

| Field | Rule |
|---|---|
| `author` | 1-64 visible characters |
| `license` | SPDX expression, at most 64 characters (letters, digits, `.+()-` and spaces) |
| `homepage` | `https://` URL, at most 256 bytes, with no user name, query or fragment |
| `logo` | `data:image/png;base64,` PNG, at most 16 KiB and 512 × 512 pixels; shown next to the integration's name instead of its letter |

Casona ignores a field that breaks a rule, logs a warning and keeps the rest of the manifest. Versions longer than 32 characters are cut. These fields need a Casona release newer than 0.1.8, and `logo` one newer than 0.1.11: older ones refuse the whole manifest.

To fill them from your package metadata, use `about`. Python reads the installed distribution (`Version`, `Author` or the name in `Author-email`, `License-Expression`, `Project-URL: Homepage`):

```python
from casona_plugin import about

manifest = {**about("casona-acme"), "setup": {...}}
```

Node reads `version`, `author` (a string or `{name}`), `license` and `homepage` from `package.json`:

```ts
import { about } from 'casona-plugin'

const manifest = { ...about(new URL('../../package.json', import.meta.url)), setup: {...} }
```

Both take a PNG file as an optional second argument and embed it as `logo`: `about("casona-acme", logo=Path(__file__).with_name("logo.png"))` or `about(pkgUrl, new URL('../logo.png', import.meta.url))`. Both throw at startup when a field breaks a rule.

## Kinds

| Kind | State | Commands |
|---|---|---|
| `sensor` | number or null, with `unit` | - |
| `binary` | bool or null | - |
| `switch` | bool or null | `turn_on`, `turn_off` |
| `dimmer` | `{on, brightness: 1–100}` | `turn_on`, `turn_off`, `set_brightness` |
| `thermostat` | `{current, heat_setpoint?, cool_setpoint?, mode, unit}` | `set_setpoints`, `set_mode` |
| `camera` | null | - |
| `button` | null | `press` |
| `media_player` | `{status, volume, source?, title?}` | `play`, `stop`, `set_volume` |

Core checks command data against the kind before the plugin sees it.

## Hub calls

From any method, `self.hub` publishes for you:

- `publish_devices(entry, devices, request)`: the full device list of the entry. Entities start unavailable with no state. Publish it again, untagged, whenever devices or entities appear or go; Casona keeps the states of the ones that stay.
- `publish_state(entry, device, entity, state, available, request=None)`: one entity's state. Use keys, not ids.
- `fire(entry, name, data, device=None, entity=None)`: event `<plugin>.<name>`, usable as an automation trigger. Declare it in the manifest.
- `log(level, message, entry)` or `Problem(hub, entry)`: log lines shown in **Settings > System > Logs**. `Problem` logs only when the message changes.
- `update_entry(entry, data)`: save new entry data, for example a rotated token.
- `notify(key, title, level="warning", audience="admin", entry=None, device=None)` and `notify_clear(key)`: a notification in the [inbox](../using/notifications.md). Node: `notify(key, title, {level, audience, entry, device})` and `notifyClear(key)`. Call them when something changes, not on every poll.

```python
await self.hub.notify("filter", {"en": "Filter change due", "it": "Cambiare il filtro"},
                      level="info", audience="all", entry=entry, device="t1")
await self.hub.notify_clear("filter")
```

The title is plain text without links, up to 100 characters, in English with optional Italian. With a `device` it opens that device; otherwise admin notifications open your integration's page. `audience="all"` shows it to every user. Keep at most 5 at a time; extras and bursts are dropped and logged.

## Rules the SDK enforces

- Requests run concurrently, at most 64 at once; repeated request ids get the cached reply.
- At most 256 queued publications or 4 MiB; beyond that publishing raises `PublishError`.
- A state equal to the last one sent is skipped, unless it answers a request.
- Log lines lose control characters and stop at 256 characters; secret-looking keys in `details` are dropped.
- A notification equal to the last one sent for its key is skipped.
- Every 30 s the SDK reports its own CPU, memory and traffic, shown under **Settings > System > Performance**.

For polling, use `polls(interval, retry_max=...)`: it staggers, backs off failures and logs counters. Never write your own sleep loop or MQTT client.

## Run Hello World

You need a [source checkout running](README.md#run-from-source), for example with `deploy/dev-seed.sh`. In `deploy/`:

```sh
./integration.sh add hello ../plugins/examples/hello/compose.yml
```

Casona keeps running; see [Install another integration](../integrations/install.md).

In Casona:

1. **Integrations** now lists **Hello**. Open it and tap **Add**.
2. Enter a name, for example `Desk`, and pick a room.
3. **Devices** shows **Hello Desk** with a **Power** switch. Toggle it.
4. Each toggle fires `hello.toggled`; pick it as an **Event** trigger in a new automation.

## Share it

Publish the image to a registry, then share a link to a Compose file like this one. Users install it with `./integration.sh add <link>`.

```yaml
services:
  hello:
    profiles: [hello]
    image: ghcr.io/example/hello@sha256:<digest>
    user: "1001:1001"
    environment:
      CASONA_PLUGIN_ID: hello
    secrets:
      - source: mqtt_hello_password
        target: mqtt_password
    networks: [bus]
    depends_on: [mosquitto]

secrets:
  mqtt_hello_password:
    file: ./secrets/mqtt_hello_password
```

`./integration.sh check <file>` runs the install check and prints `id=… image=…` or `error=<code>`. Casona never runs your file: it generates its own from your service id, image and environment.

- One service, named after its profile and the plugin id (not built in or reserved, such as `core` or `assistant`).
- The image pinned by digest; `environment` as a map of up to 32 plain values.
- Other keys only with the values above, or the `x-plugin` limits in `deploy/docker-compose.yml`. Anything else is refused, such as `command`, volumes, ports, `privileged`, `network_mode`, `container_name`, `hostname`, aliases, `include` and `extends`.
- Plain ASCII, without `$`, `\`, `!`, `&` or `*`: no variables, escapes, tags, anchors or aliases.

Keep one stable link and image repository: users upgrade by running `add` with the same link, and Casona refuses an update whose link or repository changed. For each version, update the digest in the file behind that link. Users trust you by your GitHub, GitLab or Codeberg account, or your website; every install and update is scanned for known vulnerabilities.

## Test it

```sh
pip install -e "plugins/sdk-python[test]"
cd plugins/examples/hello && pytest
```

The tests drive the plugin through a `Hub` with a fake publisher, so they need no broker. CI runs them on every change.
