# Integrations

How to connect your devices to Casona. You need to be an admin.

- [ESPHome](esphome.md): your own ESPHome boards and sensors
- [Tapo and Kasa](tapo.md): TP-Link cameras, plugs including HS103, hubs with sensors and HS220 dimmers
- [Mysa](mysa.md): Mysa baseboard and in-floor thermostats
- [Resideo](resideo.md): thermostats in the Resideo Connect app
- [Neon Clock](neon-clock.md): DIY ESP32-S3 alarm clock and internet radio
- [Speech recognition](speech.md): a Whisper server on your LAN for voice commands
- [Install another integration](install.md): add one without stopping Casona
- [Write your own](../developers/integrations.md): build an integration with the Python SDK

## Where things are

![Integrations tab with a new device found and six integrations, one turned off](../images/integrations.webp)

![An integration's page with the Devices, Connections, Log and About tabs and Add connection](../images/integration.webp)

![Found devices with add and ignore buttons](../images/found.webp)
- **Integrations** (tab bar) lists every integration, with its logo when it has one. An integration shows **Not responding**, **Offline** or **Off** only when it's one of those. Open one for its **Devices**, **Connections**, **Log** and **About** tabs. **Add connection** shows only while the integration is online and on.
- **Use** on the **About** tab turns an integration off: Casona stops all its connections, its devices show **Off** and its found devices are hidden. Nothing is deleted; turn it back on to start them again. The integration's container keeps running; stop it on the host to free its memory.
- When Casona finds a device on your network, a **New device found** card appears at the top of **Integrations** and a badge on the tab. Tap **Set up** and tap a device to add it: its address is already known, so the wizard skips that field. Tap the crossed-out eye, then **Ignore**, to hide one. Only three show at a time; add any others by hand.
- The last wizard step lists the new devices, five per page. Pick a room for each, tap **Next** for more, then **Done**.
- **Settings > System > Logs** shows what happened. It opens on **Warnings**; pick **All** to see info lines such as recoveries. Tap a line for details and related entries.

## Messages common to every integration

| Message | Meaning | What to do |
|---|---|---|
| `No answer` (wizard), `Setup failed: no answer` (log) | The integration didn't reply within 30 seconds. | Check the device or service is reachable, then tap **Next** again. |
| `plugin <name> offline` | The integration isn't running. | Wait until **Add** shows again on its page, then retry. |
| `not found` | The setup took longer than 10 minutes. | Start again from **Add**. |
| `data does not match the setup form` | A field is empty or too long. | Check the fields and retry. |
| `the device's address changed` | The found device moved to another IP while you were adding it. | Go back to the found list and tap it again. |
| `already added` | The found device was added already, for example from another tab. | Check the integration's connections. |
| `No answer` (device control), `Command <name> failed on <device>: no answer` (log) | The device didn't confirm the command. | Check its current state before trying again. |
| `Command <name> failed on <device>: <reason>` (log) | The integration refused the command. The reason is the message listed in each guide. | See that guide. |
| `Connection start failed: no answer` | The connection didn't start within 30 seconds. | Casona retries every 30 seconds while the integration is online. |
| `Plugin stopped unexpectedly` | The integration crashed or lost its connection. | The stack restarts it, and Casona starts its connections again. If it repeats, look at the lines just before it. |
| `<device> unavailable` / `<device> available again` | A device went offline or came back. | Check the device has power and network. |
| `disabled` | The device or its integration is turned off. | Turn it back on from its page. |
| `Message withheld` | The integration's message failed Casona's log checks, for example because it looked like it held a secret. | Open the log line for any remaining details; the original text isn't kept. |

## Removing a connection

![Edit device with the dialog Remove H200 Hub and its 4 devices?, the hub and its sensors listed, Cancel and Remove](../images/connection.webp)

Tap **Remove** on a device's edit page, or on the connection's page (open the integration, then the connection). Casona asks, for example, **Remove H200 Hub and its 4 devices?** and lists every device that goes, such as a hub's sensors or a strip's outlets. Tap **Remove** to confirm, or **Cancel**. Casona stops the connection and deletes it with all its devices. Dashboards and automations that used them aren't changed; update them yourself.

To keep a device that's still there out of the way, turn it off instead. A device that's gone, for example a sensor unpaired from its hub, disappears on its own once the integration stops reporting it.

To remove the integration itself, built-in or not, open it and tap **Uninstall**, or see [Install another integration](install.md#remove-it). To pause it instead, turn it off with the switch on its page.

## Setting a connection up again

Some errors say "set ... up again", for example after a password change. Open the connection, tap **Update** and fill in the setup steps again. Casona keeps the connection's devices, names, rooms, dashboards and automations, and its IP address. **Update** shows only while the integration is online and on.

- Signing in to a different account replaces the connection's devices with that account's.
- If the device moved to another IP address, or for a Neon Clock, remove the connection and **Add** it again. Casona treats the new connection's devices as new: pick their rooms again and update any dashboards and automations that used the old ones.
