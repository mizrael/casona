# Resideo

Connects the thermostats in your **Resideo Connect** app (called First Alert until October 2026) through Resideo's cloud. Sign in with the app's account; Casona keeps a sign-in token, never your password.

Thermostats that only appear in the older **Resideo - Smart Home** app (formerly Honeywell Home) aren't reachable this way.

## Add it in Casona

1. Go to **Integrations > Resideo > Add** and pick a sign-in method:
   - **Email and password**: the Resideo Connect login. Try this first.
   - **Sign in with your browser**: use it when Resideo asks for a CAPTCHA. Tap **Open Resideo sign-in**, sign in in the new tab, then paste the address of the blank or "not found" page it lands on as **Redirect address**.
   - **Paste a refresh token**: if you already have one.
2. Tap **Next**.
3. Pick a room for each thermostat (tap **Next** for more), then tap **Done**.

The connection is named after your first Resideo location, or `Resideo` if it has no name.

## What you get

One device per thermostat, with:

- A thermostat control, named after the device: current temperature, setpoints and the modes the thermostat allows (off, heat, cool, auto). Emergency heat shows as heat. While the schedule is on, a setpoint you set holds until the next schedule period; otherwise it holds until you change it.
- **Temperature** sensor, in the thermostat's units.
- **Humidity** sensor, if the thermostat reports it.

Casona reads Resideo about every 2 minutes, and again a few seconds after a change you make. If a read fails, the devices show as unavailable until one succeeds.

## Troubleshooting

| Message | What to do |
|---|---|
| `Sign-in refused: wrong email or password` | Use the Resideo Connect app's login. If it works in the app, your account may still be on the older Resideo - Smart Home system. |
| `Resideo asked for a CAPTCHA` / `Resideo blocked sign-in after too many attempts` / `Resideo’s sign-in page didn’t answer as expected` | Use **Sign in with your browser**. |
| `That isn't the address Resideo opened after sign-in` | Paste the whole address the Resideo tab lands on after sign-in. It starts with `https://login.resideo.com/ios/`. |
| `That address belongs to another sign-in: sign in again` / `Sign-in expired or already used: sign in again` | Tap **Open Resideo sign-in** again and paste the new address. |
| `Resideo did not finish the sign-in: sign in again` | You cancelled or refused access on Resideo's page. Sign in again. |
| `Sign-in refused: the refresh token was not accepted` | The token is wrong or already used. Use another method. |
| `Resideo could not list this account's devices` | Resideo signed you in but didn't return the account's devices. Accounts created directly in Resideo Connect may hit this; check the log line's code. |
| `No thermostats in this Resideo Connect account` | Add the thermostat in the Resideo Connect app first. |
| `Resideo is rate-limiting requests; try again later` / `...; retrying later` | Wait. |
| `Cannot reach Resideo` | Check Casona's internet access; Resideo may be down. For a connection already added, Casona keeps retrying. |
| `Resideo rejected the request` | Resideo refused a call. Try again later; check the log line's details. |
| `Sign-in refused: set the connection up again` (log) | Resideo no longer accepts the saved sign-in, or the connection was added before Resideo Connect support. [Set the connection up again](README.md#setting-a-connection-up-again). |
| `This thermostat cannot use mode ...`, `... setpoint out of range`, `... setpoint must be a multiple of ...` | Use a mode and setpoint the thermostat allows: steps of 0.5 °C or 1 °F. |
| `Heat setpoint above cool setpoint` | In auto, set heat at or below cool. |
| `Connected again` (log, under **All**) | Resideo is reachable again. Nothing to do. |

## Limits

- Only thermostats are added; other Resideo devices are ignored.
- Changes made in the Resideo app show up on the next read, about 2 minutes later.
- Resideo's cloud works in whole °F, so a °C setpoint can land up to 0.3 °C off.
- Uses the Resideo Connect app's unofficial service, which Resideo can change at any time.
