# Devices

![Devices tab with type and room filters, a hub with two child sensors and two devices turned off](../images/devices.webp)

![A device turned off: switch next to its name, power icon instead of its controls](../images/device.webp)
The **Devices** tab lists every device with its room, type and a status dot. Devices that belong to a hub, such as Tapo sensors, show under it.

- **All types** and **All rooms** filter the list; **Reset filters** clears them.
- Tap a device to see and control its entities. Its edit page changes the name, room, icon and whether a switch shows as a lamp or a plug.
- To delete a device, tap **Remove** on its edit page. Casona asks first, naming its connection and every device that goes with it; see [Removing a connection](../integrations/README.md#removing-a-connection).
- The dot shows whether the device is online. See [Troubleshooting](../troubleshooting.md) if it isn't.
- Admins turn a device off with the switch next to its name. A device that's off is dimmed with a power icon instead of the dot: Casona ignores its readings and events and refuses its commands, but keeps its name, room, dashboards and automations. If its integration is off, the switch is locked and the integration's badge next to it opens the integration.
