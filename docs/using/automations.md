# Automations

![Automations list: each automation's name, what it does in one sentence and a switch](../images/automations.webp)

The **Automations** tab lists automations, each with a sentence saying what it does and a switch to turn it on or off. Tap **New automation** to add one in three steps:

1. **When**: a reading goes above or below a value, something turns on or off, an event fires (for example a button press), or a time of day.
2. **Only if**: always, between two times, or while something is on or off.
3. **Do**: turn something on or off, set a thermostat mode, or press a button.

A device that's turned off never triggers an automation and reads as having no value in **Only if**; steps that control it are skipped and the rest still runs.

Times use the time zone set with `TZ` (default UTC). Details and limits: [automation notes](../notes/automations.md).
