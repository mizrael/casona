# Notes

- [state](state.md): state owner task, revisions, subscribers, WebSocket resync, device and integration on/off
- [auth](auth.md): users, sessions, tokens, rate limiting, Origin checks (CSRF, WebSocket), first-run setup code, profile update
- [assistant](assistant.md): LAN connection to Whisper, direct commands, confirmation and privacy
- [api](api.md): REST and WebSocket shapes, rooms and dashboards API, layout revision
- [tls](tls.md): Secure address (DuckDNS + Let's Encrypt), SNI fallback and hot swap, renewal, reachability ping, Pebble test
- [deploy](deploy.md): TLS, trusted local cert (mkcert), HSTS, images, signed releases, notices and sources, backup, first admin and setup code, in-app installer, image scanner, upgrades, in-app updates, rollback and recovery
- [plugins](plugins.md): MQTT contract, manifest logo, core plugin actor, turning integrations and devices off, updating connections in place, entry encryption, approval, Neon Clock radio, esphome, mysa, resideo, tapo plugs and hubs, install from a URL, in-app install and uninstall, uninstalling built-ins, manifest about fields, install record digest
- [sdk-node](sdk-node.md): TypeScript plugin SDK, npm workspace, mqtt.js glue, Node image, audit exceptions
- [automations](automations.md): automation shape, limits, dispatcher, loop guard, time zone
- [web](web.md): deslop-ui as the design rule, Home as rooms, Vue SPA serving, page titles, favicon, noindex, generated API types, live store, dashboards, device page, removing and updating connections, rooms, wizard limits, dev seed, UI language, profile, integration Info, updates card
- [discovery](discovery.md): discovery container, loopback MQTT listener, found items, validation and limits
- [logs](logs.md): log table bounds, message checks, details sanitizing, related entries, plugin lifecycle, rate limit, what core logs
- [metrics](metrics.md): Linux and container scope, private metrics history, rollups and retention
- [dependencies](dependencies.md): latest-versions rule and holds, dependency bar and PR evidence, Dependabot, locks and hashes, image digests, action SHAs, CI audits, image scan, fuzzing, Scorecard
- [cameras](cameras.md): tapo plugin, H200 child streams, battery cameras woken only on tap, stream URL checks, go2rtc registration and always-on preload, stream WebSocket relay, MSE player, sim camera
- [notifications](notifications.md): inbox store, writer task, caps, expiry, MQTT `notify`, sanitizing, updates, install checks
- [backup](backup.md): settings file format, key derivation, sections, best-effort import and report, validation, restore order, settings gate, snapshots and rollback
