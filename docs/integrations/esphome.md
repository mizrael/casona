# ESPHome

Connects boards running ESPHome firmware over the ESPHome native API.

## Before you start

1. In the node's YAML, turn on the API with an encryption key:

   ```yaml
   api:
     encryption:
       key: "<32-byte base64 key>"
   ```

   The ESPHome dashboard and the [ESPHome docs](https://esphome.io/components/api.html) can generate a key. Flash the node.
2. Give the node a fixed IP address, with a DHCP reservation in your router or a static IP in its YAML.
3. Keep the key at hand: Casona asks for it.

## Add it in Casona

1. If the node shows on the found card at the top of **Integrations**, tap it and enter only the **Encryption key**. Casona uses port `6053`.
2. Otherwise, or if you changed `api: port:`, go to **Integrations > ESPHome > Add** and fill in:
   - **Host**: the node's IP address.
   - **Port**: leave `6053` unless you changed it.
   - **Encryption key**: the key from the YAML.
3. Tap **Next**. Casona connects to the node and checks the key.
4. Pick a room for the node, then tap **Done**.

## What you get

One device per node, named after its friendly name (or its node name), with:

- sensors (with their units), binary sensors, switches, lights (on/off only) and buttons;
- an event `esphome.event` with its `event_type` for each ESPHome `event` entity, usable as an automation trigger.

When the node goes offline its entities show as unavailable and come back on their own.

## Troubleshooting

| Message | What to do |
|---|---|
| `Cannot reach the node` | Check the IP and port, that the node is on and that `api:` is in its YAML, then tap **Next** again. For a node already added, Casona keeps retrying. |
| `Sign-in refused: wrong encryption key` (wizard) | Copy the key again from the node's YAML. Reflash if you changed it. |
| `Sign-in refused: set the node up again` (log) | The node's key changed. [Set the node up again](README.md#setting-a-connection-up-again) with the new key. |
| `Host and encryption key are required` | Fill in both fields. |
| `Connected again` (log) | The node is back after a problem; nothing to do. |

## Limits

- Climate (thermostat) entities, light brightness and colour, and other ESPHome entity types aren't mapped yet.
- Auto-discovery can't see your LAN when Casona runs in Docker Desktop on macOS; add the node by IP instead.
