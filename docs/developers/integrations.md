# Write your own integration

An integration (plugin) is a separate process that talks to Casona over MQTT 5. Casona asks it to set up accounts, start and stop them and run commands; the plugin reports devices, states, events and logs. The [Python SDK](../../plugins/sdk-python/) handles the wire format, so a plugin is one class.

Start from the [Hello World example](../../plugins/examples/hello/): one virtual switch, about 60 lines.

## How it fits together

```mermaid
flowchart LR
  UI[Web app] -- REST --> Core
  Core -- setup / start / stop / command --> MQTT[(Mosquitto)]
  MQTT --> Plugin
  Plugin -- manifest / devices / state / event / log --> MQTT
  MQTT --> Core
```

- The plugin id is its MQTT user name, for example `hello`. All topics are under `hub/plugins/<id>/`.
- An **entry** is one configured account or device, created by the setup wizard. Its data is stored encrypted and handed back on every `start`.
- A **device** has **entities**. Each entity has a kind, which fixes its state and commands.

The wire format and every limit: [plugin notes](../notes/plugins.md). JSON Schemas: [`docs/contract/`](../contract/).

## The plugin class

Subclass `casona_plugin.Plugin` and override what you need:

| Method | Called when | Return or raise |
|---|---|---|
| `setup(data, context, callback)` | The user submits a wizard step | `Done(title, data)` to create the entry, `Form(schema, context)` for another step, `Redirect(url, context)` for a sign-in page |
| `start(entry, data, request)` | The entry starts, and after every reconnect | Publish devices and states, tagged with `request` |
| `stop(entry)` | The entry is removed or stopped | Release its resources |
| `command(entry, device, entity, name, data, request)` | Someone uses a control or an automation runs | Do it, publish the new state tagged with `request` |

Raise `PluginError("Fixed message")` to refuse; the user sees the message. Keep messages short, fixed and free of secrets.

Then call `asyncio.run(run(MyPlugin(), "myid"))`. `run` connects with `CASONA_MQTT_HOST`, `CASONA_MQTT_PORT` and the password in `CASONA_MQTT_PASSWORD_FILE`, announces the manifest and reconnects on its own.

## Manifest

```python
manifest = {
    "version": "0.1.0",
    "setup": {...},   # JSON Schema of the first wizard form
    "events": {...},  # event name -> JSON Schema of its data
}
```

The web app draws the form from the schema, keeping property order. Use `title` for labels.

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

- `publish_devices(entry, devices, request)`: the full device list of the entry. Entities start unavailable with no state.
- `publish_state(entry, device, entity, state, available, request=None)`: one entity's state. Use keys, not ids.
- `fire(entry, name, data, device=None, entity=None)`: event `<plugin>.<name>`, usable as an automation trigger. Declare it in the manifest.
- `log(level, message, entry)` or `Problem(hub, entry)`: log lines shown in **Settings > Logs**. `Problem` logs only when the message changes.
- `update_entry(entry, data)`: save new entry data, for example a rotated token.

## Rules the SDK enforces

- Requests run concurrently, at most 64 at once; repeated request ids get the cached reply.
- At most 256 queued publications or 4 MiB; beyond that publishing raises `PublishError`.
- A state equal to the last one sent is skipped, unless it answers a request.
- Log lines lose control characters and stop at 256 characters; secret-looking keys in `details` are dropped.
- Every 30 s the SDK reports its own CPU, memory and traffic, shown under **Settings > System > Performance**.

For polling, use `polls(interval, retry_max=...)`: it staggers, backs off failures and logs counters. Never write your own sleep loop or MQTT client.

## Run Hello World

You need a [source checkout running](README.md#run-from-source), for example with `deploy/dev-seed.sh`. In `deploy/`:

```sh
./mqtt-user.sh hello
docker compose kill -s HUP mosquitto
docker compose -f docker-compose.yml -f ../plugins/examples/hello/compose.yml --profile hello up -d --build hello
```

Casona keeps running throughout; see [Install another integration](../integrations/install.md) for what each step does.

In Casona:

1. **Integrations** now lists **Hello**. Open it and tap **Add**.
2. Enter a name, for example `Desk`, and pick a room.
3. **Devices** shows **Hello Desk** with a **Power** switch. Toggle it.
4. Each toggle fires `hello.toggled`; pick it as an **Event** trigger in a new automation.

## Test it

```sh
pip install -e "plugins/sdk-python[test]"
cd plugins/examples/hello && pytest
```

The tests drive the plugin through a `Hub` with a fake publisher, so they need no broker. CI runs them on every change.
