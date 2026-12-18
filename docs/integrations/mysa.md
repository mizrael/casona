# Mysa

Connects Mysa thermostats through your Mysa account.

## Before you start

1. Make sure you can sign in to the Mysa app with an email and password.
2. Check your models. Supported: baseboard V1 and V2 (including Lite) and in-floor V1. Not supported: Mysa for AC, and other models; Casona skips them.

## Add it in Casona

1. Go to **Integrations > Mysa > Add**.
2. Fill in **Email** and **Password** from the Mysa app, then tap **Next**. Casona keeps a sign-in token, not your password.
3. If your account has more than one home, pick it under **Home** and tap **Next**. Add each home as its own connection.
4. Pick a room for each thermostat (tap **Next** for more), then tap **Done**.

## What you get

One device per supported thermostat, with:

- **Thermostat**: current temperature, heat setpoint, and modes off and heat. Celsius only.
- **Humidity** sensor.
- **Floor temperature** sensor on in-floor models.

Changes usually show up live. A change you make in Casona counts as done only once the thermostat confirms it.

## Troubleshooting

| Message | What to do |
|---|---|
| `Email and password are required` | Fill in both. |
| `Sign-in refused: wrong email or password` | Check them in the Mysa app. |
| `Mysa asked for a sign-in step Casona does not support` | Mysa asked for an extra step, such as a new password or a verification code. Finish any one-time prompt in the Mysa app and try again. If Mysa always asks for a code, Casona can't sign in. |
| `Mysa is rate-limiting requests; try again later` / `...; retrying later` (log) | Wait a few minutes, then try again. In the log, Casona retries on its own. |
| `Cannot reach Mysa` | Check Casona's internet access; Mysa may be down. During setup tap **Next** again; for a connection already added, Casona keeps retrying. |
| `This Mysa account has no homes` | Set up a home in the Mysa app first. |
| `Sign-in refused: set the connection up again` (log) | Mysa no longer accepts the saved sign-in. [Set the connection up again](README.md#setting-a-connection-up-again). |
| `Live updates from Mysa are unavailable; retrying` (log) | Casona keeps retrying and reads a thermostat from Mysa when it has been silent for 5 minutes, so updates can lag. |
| `Skipped 1 thermostat Casona does not support (model)` / `Skipped N thermostats ...` (log, under **All**) | Those models aren't supported yet. |
| `this thermostat doesn't support that mode`, `this thermostat doesn't cool`, `This thermostat supports only off and heat`, `This thermostat only heats` | Use off or heat and a heat setpoint. |
| `Heat setpoint must be between <min> and <max>` | Pick a setpoint in that range. |
| `Mysa is busy; try again` / `The thermostat did not apply the change` / `Mysa did not accept the command` | Try again in a few seconds; check the thermostat is online. |
| `Entry data is incomplete; set the connection up again` | [Set the connection up again](README.md#setting-a-connection-up-again). |

## Limits

- Casona renews its Mysa sign-in on its own. If Mysa refuses the saved sign-in, for example after a password change or when its long-lived token expires, you see `Sign-in refused: set the connection up again` and must [update the connection](README.md#setting-a-connection-up-again).
- Thermostats added to or removed from the home show up or disappear within 30 minutes.
- Mysa for AC and models other than baseboard V1/V2 and in-floor V1 aren't supported.
- Modes are off and heat only; temperatures are in Celsius.
