# Tapo cameras

Connects TP-Link Tapo cameras on your network for live view, motion and person events, and the privacy switch.

## Before you start

Do these in the Tapo app on your phone:

1. Open the camera, then its settings: **Advanced Settings > Camera Account**. Create a camera account (username and password). This is not your TP-Link cloud login.
2. On newer firmware, turn on **Me > Tapo Lab > Third-Party Compatibility**. Without it the camera may refuse the camera account. Older firmware doesn't have this switch and doesn't need it. Menu names can change between app versions.
3. Give the camera a fixed IP address with a DHCP reservation in your router. Casona stores the camera by its IP.

## Add it in Casona

1. If the camera shows on the found card at the top of **Integrations**, tap it; its IP is already known. Otherwise go to **Integrations > Tapo > Add**.
2. Fill in:
   - **Camera IP** (only when adding by hand): the camera's IP address, such as `192.168.1.20`, not a name.
   - **Camera account**: the username from step 1.
   - **Password**: the camera account's password.
3. Tap **Next**. Casona checks the camera over ONVIF, asks for its video stream and signs in.
4. Some firmware won't accept the camera account for the privacy switch. Casona then asks for **Tapo cloud password**: enter your TP-Link cloud password and tap **Next**.
5. Pick a room for the camera, then tap **Done**.

## What you get

One device per camera, named `Tapo <model>`, with:

- **Camera**: live view on the device page and on dashboards, for any signed-in user.
- **Privacy**: a switch that turns the camera's privacy mode on and off. Casona checks it about once a minute, so changes made in the Tapo app show up about a minute later.
- Events for automations: `tapo.motion_detected`, and `tapo.person_detected` only on cameras that report person detection.

## Troubleshooting

| Message | What to do |
|---|---|
| `Camera IP, account and password are required` | Fill in all three. The IP must be an address such as `192.168.1.20`, not a name. |
| `Cannot reach the camera over ONVIF` | Check the IP and that the camera is on the same network as Casona. Turn on Third-Party Compatibility if your firmware has it. |
| `Sign-in refused: wrong camera account or password` | Use the camera account from **Advanced Settings > Camera Account**, not your TP-Link login. |
| `Cannot reach the camera stream` | The video stream didn't answer. Check the camera is on, then try again. |
| `Sign-in refused: the stream rejected the camera account` | Check the camera account; if it's right, re-create it in the Tapo app and try again. |
| `The camera did not report its MAC address` / `The camera has no ONVIF motion events` | This camera model or firmware isn't supported. Update the firmware and try again. |
| `Cannot sign in to the camera` | The Tapo sign-in (used for the privacy switch) failed for a reason other than a wrong password. Try again. |
| `No answer` | The checks took longer than 30 seconds. Check the camera is reachable and try again. |
| `Sign-in refused: wrong Tapo cloud password` | Enter the password of your TP-Link cloud account. |
| `Cannot reach the camera` (log) | The camera is offline or changed IP. Casona keeps retrying. If the IP changed, set a DHCP reservation and [set it up again](README.md#setting-an-account-up-again). |
| `Sign-in refused: set the camera up again` (log) | The camera account or cloud password changed. [Set the camera up again](README.md#setting-an-account-up-again). |
| `The camera rejected the command` | The privacy switch didn't change. Try again; check the camera is online. |
| `Connected again` / `Signed in again` (log, under **All**) | The camera recovered. Nothing to do. |

## Limits

- Tapo cameras only. Tapo plugs, bulbs and hubs aren't supported yet.
- Newer firmware sign-in methods, H.265 video and person detection haven't been tested on every camera; results depend on the model and firmware.
- At most 16 live views can be open at once, across all cameras and people.
- Auto-discovery can't see your LAN when Casona runs in Docker Desktop on macOS; add the camera by IP instead.
