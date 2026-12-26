# sdk-node

TypeScript implementation of the plugin contract (`plugins/sdk-node`, package `casona-plugin`), mirroring sdk-python.

- One npm workspace in `plugins/` (`sdk-node`, `mysa`) with one lockfile; every version is exact. `tsc -b` builds to `dist/`; tests are `node:test` on the compiled output, MQTT glue against an in-process aedes broker.
- `mqtt` (mqtt.js 5) is the client: MQTT 5, clean session, no-local subscriptions, retained `online` after subscribing; LWT is retained `lost`, SIGTERM publishes retained `offline`, an uncaught exception publishes `crashed` and exits 1. Publishing while disconnected fails at once and every publish times out after 10 s, so a request handler never hangs on the broker.
- Request ids must match `[A-Za-z0-9_-]{1,64}` and `expires` must be a safe integer at most 1 h ahead, or the request is dropped, so the 1024-entry reply cache can't be pinned; expired entries are evicted before the duplicate check.
- Shutdown publishes `offline` and disconnects within 10 s each, then force-closes so the LWT covers a stuck broker.
- Hub warnings carry error class names only, never request data.
- Image: built on `node:26.15.1-trixie-slim`, run on `gcr.io/distroless/nodejs26-debian13:nonroot` (both by digest, same Node line as CI and `@types/node`). Dev dependencies, sources, tests and other platforms' aws-crt binaries are removed.
- CI runs `npm audit --omit=dev --audit-level=high`. uuid is overridden to a fixed version (see [dependencies](dependencies.md)).
- `about(packageJson, logo?)` reads version, author, license and homepage, and embeds an optional PNG as `logo`, once at startup and throws on what core would drop, mirroring sdk-python's `about(dist)`.
