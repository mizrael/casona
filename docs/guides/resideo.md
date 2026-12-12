# Resideo

Connects Honeywell Home / Resideo thermostats through Resideo's cloud. You sign in with your own developer app, so you need a free Resideo developer account.

## Before you start

1. Open Casona from the address you'll always use for it, over `https://`. The sign-in comes back to that address.
2. In Casona, go to **Integrations > Resideo > Add**. Copy the **Redirect URI** shown at the top with the copy button. It looks like `https://<your Casona address>/api/v1/setup/callback`.
3. Open the **Resideo portal** button (developer.honeywellhome.com), sign in or register, and create a new app. Paste the Redirect URI as its callback URL, exactly, with no extra characters.
4. Open the app and copy its **Consumer Key** and **Consumer Secret**.

## Add it in Casona

1. On the same Add screen, fill in **Consumer key** and **Consumer secret**, then tap **Next**.
2. Tap **Sign in with Resideo** within 10 minutes. Sign in with your Honeywell Home account and allow access to your devices.
3. Resideo sends you back to Casona, which finishes the sign-in.
4. Pick a room for each thermostat (tap **Next** for more), then tap **Done**.

The account is named after your first Resideo location, or `Resideo` if it has no name.

## What you get

One device per thermostat, with:

- A thermostat control, named after the device: current temperature, setpoints and the modes the thermostat allows (off, heat, cool, auto). Emergency heat shows as heat. If no hold is active, a setpoint you set holds until the next schedule period; an existing hold is kept.
- **Temperature** sensor, in the thermostat's units.
- **Humidity** sensor, if the thermostat reports it.

Casona reads Resideo about every 2 minutes, so changes made elsewhere show up on the next read. If a read fails, the devices show as unavailable until one succeeds.

## Troubleshooting

| Message | What to do |
|---|---|
| The Resideo page says the redirect URI or callback doesn't match | Make the app's callback URL exactly the Redirect URI Casona shows, and open Casona from that same address. |
| `Sign-in refused: check the consumer key and secret` | Copy both again from your app at developer.honeywellhome.com, then start a fresh sign-in. |
| A page showing `invalid sign-in` after you sign in at Resideo | The sign-in took longer than 10 minutes, was already used, or wasn't recognized. Start again from **Add**. |
| You land back on the empty Add screen | You cancelled or refused access at Resideo. Fill in the key and secret and try again. |
| `Resideo is rate-limiting requests; try again later` / `...; retrying later` | Wait. Resideo limits how often an app can call it. |
| `Cannot reach Resideo` | Check Casona's internet access; Resideo may be down. During setup start again; for an account already added, Casona keeps retrying. |
| `Resideo rejected the request` | Resideo refused a call. Try again later; check the log line's details. |
| `Sign-in refused: set the account up again` (log) | Resideo no longer accepts the saved sign-in, or the app was deleted. [Set the account up again](README.md#setting-an-account-up-again). |
| `this thermostat doesn't support that mode`, `This thermostat cannot use mode ...`, `... setpoint out of range`, `... setpoint must be a multiple of ...` | Use a mode and setpoint the thermostat allows: steps of 0.5 °C or 1 °F. |
| `Heat setpoint above cool setpoint` | In auto, set heat at or below cool. |
| `Connected again` (log, under **All**) | Resideo is reachable again. Nothing to do. |

## Limits

- Only thermostats are added; other Resideo devices are ignored.
- Changes made in the Resideo app show up on the next read, about 2 minutes later.
- After **Next**, the Resideo sign-in must finish within 10 minutes.
