# Devices

![Devices tab with type and room filters, a camera hub with two cameras under it, one device not responding and one turned off](../images/devices.webp)

![A thermostat's page: the temperature with its target and mode, and the last 24 hours beside it](../images/device.webp)

The **Devices** tab lists every device with its room and type. A device shows **Not responding** or **Off** only when it's one of those. Devices that belong to a hub, such as Tapo sensors, show under it.

- **All types** and **All rooms** filter the list; **Reset filters** clears them.
- Tap a device to see and control it. Each reading has a named tab, and buttons such as **Restart** are at the bottom with **Press**. **Edit** changes the name, room, icon and whether a switch shows as a lamp or a plug.
- To delete a device, tap **Remove** on its edit page. Casona asks first, naming its connection and every device that goes with it; see [Removing a connection](../integrations/README.md#removing-a-connection).
- **Not responding** means Casona can't reach the device. See [Troubleshooting](../troubleshooting.md).
- Admins turn a device off with **Use this device** on its edit page. A device that's off is dimmed and shows **Off**: Casona ignores its readings and events and refuses its commands, but keeps its name, room, dashboards and automations. Its page has a button to use it again. If its integration is off, the switch is locked and the page links to the integration.
