# Tapo and Kasa

Connects TP-Link devices on your network:

- Kasa HS220: power and brightness.
- Kasa HS103: power only on legacy local models.
- Compatible cameras such as C100: live view, motion events, person events when available and the privacy switch.
- C410 battery camera on Wi-Fi: live view on your network, and **Battery** in %, checked every 30 minutes. It [has no RTSP](https://www.tp-link.com/us/support/faq/4465/), so Casona uses TP-Link's local stream and signs in with your TP-Link ID password.
- Cameras and doorbells paired to an H200, such as D230: live view through the hub, on your network. Add the H200, not the camera.
- Smart plugs and power strips (P100, P105, P110, P110M, P115, P300 and similar): on/off per outlet; power and energy today on models that measure them.
- Hubs H100 and H200 with their sensors: T310/T315 temperature and humidity, T110 contact, T100 motion, S200B button.

## Before you start

Give each network device a fixed IP address with a DHCP reservation in your router. Casona stores devices by IP.

### Kasa HS220 and HS103

Use **Tapo** for Kasa too. Legacy HS103 and HS220 devices need no credentials; keep them on a trusted LAN. Authenticated HS220 devices use your TP-Link ID.

### Cameras

Do these in the Tapo app on your phone:

1. In **Home**, tap the camera. In **Live View**, tap the gear at the top right, then **Advanced Settings > Camera Account**.
2. [Create a camera username and password](https://www.tp-link.com/us/support/faq/2790/). These are separate from your TP-Link ID.

### Plugs and hubs

Use the TP-Link ID of the account that added the device. Pair the hub's sensors in the Tapo app first; Casona picks up sensors you pair later on its own.

### Third-Party Compatibility

Some firmware refuses local sign-in unless this is enabled. In Tapo, check **Me > Third-Party Services > Third-Party Compatibility**. In Kasa, check **Me > Settings > Third-Party Compatibility**. [Read TP-Link's security warning](https://www.tp-link.com/us/support/faq/4416/) before enabling it.

## Add it in Casona

1. If the device shows on the found card at the top of **Integrations**, tap it; its IP is already known. Otherwise go to **Integrations > Tapo > Add**.
2. Enter only the **IP address**, such as `192.168.1.20`, and tap **Next**. Casona identifies the device before asking for credentials. No device type is needed.
3. For a camera:
   - **Camera username** and **Camera password**: the local account from the camera steps above.
   - Tap **Next**. Casona checks the camera over ONVIF, asks for its video stream and signs in.
   - Some firmware won't accept the camera account for the privacy switch. Casona then asks for **Tapo cloud password**: enter your TP-Link cloud password and tap **Next**.
4. For a C410: enter your **Tapo cloud password** (your TP-Link ID password) and tap **Next**. Casona keeps it encrypted: the camera needs it to report its battery.
5. For a plug, hub or dimmer that asks for an account: enter **TP-Link email** and **Password** and tap **Next**. Casona keeps only what the device needs to sign in again, encrypted: a key derived from them, or the email and password themselves on the H200 and on firmware whose sign-in needs them.
6. Pick a room for each new device (each outlet of a power strip, each hub sensor), then tap **Done**.

## What you get

### Dimmers

Tap the bulb to switch power. While on, move **Brightness** from 1% to 100%. Off is separate; the disabled slider shows the reported level. Physical changes are polled every 10 seconds. Tested with simulated legacy and authenticated HS220 responses, not hardware.

### Voice

Admins can open **Devices > integration entry > Edit** to rename a device, change its room or select **No room**. Display type and icon are optional: a plug shown as a lamp still cannot dim.

Use a unique device name. For a dimmer named **Desk** and a plug named **Fan**:

| English | Italian |
| --- | --- |
| Turn on Desk | Accendi Desk |
| Set Desk to 60 percent | Imposta Desk al 60 per cento |
| Turn Desk off | Spegni Desk |
| Turn on Fan | Accendi Fan |
| Turn Fan off | Spegni Fan |

Use whole percentages from 1% to 100% on a dimmer that's already on. Brightness never turns it on. Plugs accept power commands only.

### Cameras

One device per camera, named `Tapo <model>`, with:

- **Camera**: live view on the device page and on dashboards, for any signed-in user.
- **Privacy**: a switch that turns the camera's privacy mode on and off. Casona checks it about once a minute, so changes made in the Tapo app show up about a minute later.
- Events for automations: `tapo.motion_detected`, and `tapo.person_detected` only on cameras that report person detection.

**Live view** has two modes, set in **Devices > the camera > Edit**. **On demand** (the default) shows the last preview, with its time, and a play button; the camera connects only when you tap play, and pause stops it. **Always on** keeps it streaming, so it plays at once on the device page and on dashboards. Casona warns when the camera is a battery model or reports a battery: always on drains it quickly. Battery cameras can also take a **Preview** every 15 min, 1 h or 3 h; each one wakes the camera for a few seconds. Watching live also saves a preview and restarts that schedule.

### Plugs

One device per plug, or per outlet on a power strip, named as in the Tapo app:

- **Power**: on/off switch.
- On metering models (P110, P110M, P115 and similar): **Power** in W and **Energy today** in kWh.
- Casona checks plugs every 10 seconds, so a change made in the Tapo app shows up within 10 seconds.

### Hubs

- The hub: **Siren** switch (sounds the hub's alarm).
- One device per paired sensor, named as in the Tapo app:
  - T310/T315: **Temperature** and **Humidity**.
  - T110: **Open** (on when open). Events `tapo.opened`, `tapo.closed`.
  - T100: **Motion**. Event `tapo.motion_detected`.
  - S200B: events `tapo.pressed`, `tapo.double_pressed`, `tapo.rotated`.
  - Every sensor: **Battery low**, plus **Battery** in % on sensors that report it. A low battery also writes a warning to the log.
  - Paired cameras and doorbells: **Camera** (live view through the hub), plus read-only battery percentage and low-battery status when the hub reports them. D230 reports these on some H200 firmware; C410 reporting is unverified. No motion, doorbell press or two-way audio.
- Casona asks the hub every 2 seconds, so events arrive up to 2 seconds late.

## Troubleshooting

| Message | What to do |
|---|---|
| `Enter the device's IP address, such as 192.168.1.20` | Use the IP address, not a name. |
| `Camera IP, account and password are required` | Fill in the camera account and password. |
| `Device not identified` | Confirm the IP in the Tapo app and check the device is on Casona's network, then retry. No credentials are needed for this check. |
| `Cannot reach the camera over ONVIF` | Check the IP and network, then check [Third-Party Compatibility](#third-party-compatibility). |
| `Camera sign-in refused` | Check the local Camera Account, not the TP-Link ID, for both camera and stream access. |
| `Cannot reach the camera stream` | The video stream didn't answer. Check the camera is on, then try again. |
| `The camera did not report its MAC address` / `The camera has no ONVIF motion events` | This camera model or firmware isn't supported. Update the firmware and try again. |
| `Cannot sign in to the camera` | The Tapo sign-in (used for the privacy switch) failed for a reason other than a wrong password. Try again. |
| `No answer` | The checks took longer than 30 seconds. Check the camera is reachable and try again. |
| `Tapo cloud sign-in refused` | Check your TP-Link ID password and [Third-Party Compatibility](#third-party-compatibility). |
| `Cannot reach the camera` (log) | The camera is offline or changed IP. Casona keeps retrying. If the IP changed, set a DHCP reservation and [set it up again](README.md#setting-a-connection-up-again). |
| `Sign-in refused: set the camera up again` (log) | The camera account or cloud password changed. [Set the camera up again](README.md#setting-a-connection-up-again). |
| `The camera rejected the command` | The privacy switch didn't change. Try again; check the camera is online. |
| `Hub sign-in refused` / `TP-Link sign-in refused` | Check the owner's email (including capitalization) and [Third-Party Compatibility](#third-party-compatibility). A refusal doesn't prove the password is wrong. |
| `TP-Link email and password are required` | Fill in both. |
| `Casona does not support this TP-Link device` | Check the supported models above. The HS220 must report writable brightness. |
| `Cannot reach the device` | The plug or hub didn't answer. Check it's on and on the same network as Casona. Casona keeps retrying in the background. |
| `Sign-in refused: set the device up again` (log) | Your TP-Link password changed. [Set the device up again](README.md#setting-a-connection-up-again). |
| `The device rejected the command` | The switch didn't change. Try again; check the device is online. |
| `Skipped N hub devices Casona does not support (models)` (log) | Those hub sensors (for example T300 water leak or KE100 radiator valves) aren't supported yet. The others work. |
| `Battery low` (log) | Replace the sensor's battery. |
| `Connected again` / `Signed in again` (log, under **All**) | The device recovered. Nothing to do. |

## Limits

- Tapo bulbs, light strips and hub sensors other than the ones listed above aren't supported yet.
- Live view through the H200 needs hub firmware that accepts the SHA-256 cloud password hash (reported working on 1.7.7). The C410's audio is silent.
- Plugs and hubs are tested against python-kasa's recorded device data, not every firmware revision.
- A door opened and closed between two hub checks still fires `opened` and `closed`, but **Open** may not change.
- Newer firmware sign-in methods, H.265 video and person detection haven't been tested on every camera; results depend on the model and firmware.
- At most 16 live views can be open at once, across all cameras and people.
- Auto-discovery can't see your LAN when Casona runs in Docker Desktop on macOS; add the camera by IP instead.
