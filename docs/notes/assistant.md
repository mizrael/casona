# Assistant

- The browser talks only to Casona. Voice and status require sign-in; settings require an admin. Normal Origin checks apply regardless of browser IP or forwarding headers.
- Casona runs on the home LAN. Keep Whisper on Homeserver's loopback. The separate LAN-only HTTPS proxy must allow only Casona to reach `GET /health` and `POST /v1/audio/transcriptions`. No public or forwarded access to those endpoints.
- [Deployment](deploy.md) pairs core, not the microphone. The link pins a private IPv4 and one proxy issuer root for `https://speech.example.internal:9443`. Core verifies the name and chain without DNS, system roots or redirects, and sends the link bearer only to those two routes.
- Managed recognition accepts only language changes (Auto EN/IT by default). Missing or invalid managed credentials leave speech offline, never on another server. Restore keeps the managed link; backups exclude it.
- Without provisioning, the existing admin HTTPS origin and private IPv4 settings use platform trust and require reapproval after restore. Neither mode changes microphone consent.
- Signed-in users share a per-user limit of one active request and ten utterances per minute. `POST /api/v1/assistant/utterances` accepts 16 kHz mono PCM16 WAV (10 s, 512 KiB) or JSON `{"text":"accendi la radio"}` (1 KiB text). Typed input never contacts Whisper.
- Core matches EN/IT phrases to entity capabilities, not brands. `risky` holds the entire action list for 30 s; POST or DELETE `/api/v1/assistant/confirmations/{id}` once with the original credential. Unknown outcomes are never retried.
- An explicit percentage selects dimmer brightness, not a thermostat setpoint. Check power again at dispatch and on the device: some dimmers turn on when brightness changes.
- `assistant` logs outcomes and health transitions, not transcripts. Audio is never saved. Only the last 100 command transcripts and timings stay in memory; command events retain the caller.
- Admin `POST /api/v1/assistant/transcribe` accepts only the same WAV format (320,044 bytes max), shares the utterance limit and uses the saved language. It returns only `{language, text}` without routing, confirmations, audit or history.
