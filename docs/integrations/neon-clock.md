# Neon Clock

[Neon Clock](https://github.com/mizrael/neon-clock) is a personal DIY alarm clock project built around an ESP32-S3, not a commercial product.

## Add it in Casona

1. Go to **Integrations > Neon Clock > Add** and enter the clock's IP address.
2. On the clock, open **Settings > TLS**. Compare the eight fingerprint digits with those shown in Casona. Stop if they don't match.
3. Open the HTTPS `/agent` link. Check that the browser certificate's SHA-256 fingerprint starts with the same eight digits before entering any code.
4. Tap the TLS lock on the clock. Enter the one-time code on the `/agent` page.
5. Paste the agent token into Casona and choose a room.

## Controls

The device page lets you play saved stations and adjust speaker volume. The same volume applies to alarms.

If the clock's certificate changes, remove the old entry and pair again.
