# Web UI

- Vue 3 + TS + Vite in `web/`; core serves `CASONA_WEB` (image: `/web`) with `index.html` fallback, so the SPA is same-origin and keeps `script-src 'self'`. `/assets/*` are content-hashed and cached immutable (a missing asset is a 404, never `index.html`); `/api/*` is `no-store` (login and token secrets); the rest is `no-cache`.
- Types come from `web/openapi.json` (written by core's `openapi_file_is_current` test with `UPDATE_SCHEMAS=1`) through `npm run gen`; CI fails if either is stale. Client is `openapi-fetch`. WebSocket messages are typed by hand in `live.ts` (not in OpenAPI).
- Auth is the session cookie only; nothing is stored in localStorage. A 401 sends the user to Login.
- One WebSocket per session (`live.ts`): snapshot replaces state; state events at or below the snapshot revision are ignored; `gap` marks the store stale until the next snapshot. On close the store goes stale and reconnects with jittered backoff once `/auth/me` answers; a 401 stops it.
- No `v-html` (lint error). Icons are SVG element lists rendered by `Icon.vue`. No static `style` attributes: Vue may stringify static trees to `innerHTML`, which CSP would block.
- Home is rooms first: room tiles, then the room's entities, then one entity screen per kind. Rooms are labels on devices (`PATCH /devices/{id}`), stored in `device_labels` and re-applied when the plugin re-sends its devices.
- The automation wizard covers one trigger, one optional condition and one action. Bodies it can't show (more steps, `all`/`any`/`not`, ...) are listed with on/off and delete only. Names become ids (`a-z0-9_`), so a name can't change after saving.
- Automations have `enabled` (default true); disabled ones stay stored but are left out of the dispatcher index.
- The `user` role gets no tab bar: Home, rooms and entities only, sign out on Home. Admin routes are guarded in the router; the API enforces roles anyway.
- Plugin approval stays on the host (`mqtt-user.sh`); the Plugins screen lists plugins and entries and runs setup wizards rendered from each step's JSON Schema. Plugins with `oauth_portal` get a 3-step wizard: redirect URI with copy and portal link above the form, one sign-in button, then done; the page finishes the step itself when it loads with `?flow=`.
- Dev stack: `deploy/dev-seed.sh` builds, starts two simulated ESPHome nodes, creates `admin` (password in `deploy/secrets/admin_password`), sets up the first node, assigns its room and adds one automation; the second node is left to be found.
- Found cards: the Plugins tab badge comes from the WebSocket `found` count; the Plugins screen refetches `/found` when it changes. Setup from a card hides the prefilled fields and sends `found`; every setup ends with a room picker (existing rooms, max 4).
