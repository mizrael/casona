# Assistant

- The browser talks only to Casona. Voice and status require sign-in; settings require an admin. Normal Origin checks apply regardless of browser IP or forwarding headers.
- Casona runs on the home LAN. Keep Whisper on Homeserver's loopback. The separate LAN-only HTTPS proxy must allow only Casona to reach `GET /health` and `POST /v1/audio/transcriptions`. No public or forwarded access to those endpoints.
- [Deployment](deploy.md) pairs core, not the microphone. Core saves the validated HTTPS origin and private IPv4 in SQLite's `whisper` row, separate from manual settings. The bearer and issuer root stay in the protected link.
- Core checks the saved endpoint against the link at startup. A valid replacement updates the row. Missing or invalid links leave paired speech offline, even if a manual server was approved. Settings exports and restores omit the pairing.
- Core connects directly to the pinned IP, verifies the TLS hostname with only the paired root and sends the bearer only to those two routes. No DNS or redirects. Admins can change only the language (Auto EN/IT by default).
- Without provisioning, the existing admin HTTPS origin and private IPv4 settings use platform trust and require reapproval after restore. Neither mode changes microphone consent.
- Signed-in users share a per-user limit of one active request and ten utterances per minute. `POST /api/v1/assistant/utterances` accepts 16 kHz mono PCM16 WAV (10 s, 512 KiB) or JSON `{"text":"accendi la radio"}` (1 KiB text). Typed input never contacts Whisper.
- Core matches EN/IT phrases to entity capabilities, not brands. `risky` holds the entire action list for 30 s; POST or DELETE `/api/v1/assistant/confirmations/{id}` once with the original credential. Unknown outcomes are never retried.
- An explicit percentage selects dimmer brightness, not a thermostat setpoint. Check power again at dispatch and on the device: some dimmers turn on when brightness changes.
- `assistant` logs outcomes and health transitions, not transcripts. Audio is never saved. Only the last 100 command transcripts and timings stay in memory; command events retain the caller.
- Admin `POST /api/v1/assistant/transcribe` accepts only the same WAV format (320,044 bytes max), shares the utterance limit and uses the saved language. It returns only `{language, text}` without routing, confirmations, audit or history.
