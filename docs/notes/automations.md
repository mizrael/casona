# Automations

- Stored as JSON in `automations` (migration 0003); the API stores the parsed body, so unknown keys never reach the DB. Rows that no longer parse are logged and skipped at startup.
- Each `when`/`if`/`do` item is a flat struct with `deny_unknown_fields`, then compiled; exactly one discriminator key is allowed, so errors name the bad key.
- Limits: 256 automations, 64 KiB body, 32 steps (and 32 items per `all`/`any`), 8 levels of `if`, `wait` 0..86400 s, 16 KiB per `data`/`to`.
- Save-time checks: command targets must be known entities and pass `check_command` for their kind; fired events must be `user.*`; event triggers can't use `core`/`state`/`device`/`command`/`plugin` types. Runtime rechecks through the plugin actor.
- Dispatcher (`engine.rs`) is the first internal Hub subscriber. Per envelope it does one `HashMap` lookup (by entity for `state.changed`, by type otherwise) and `tokio::spawn`s runs; no I/O, no awaits besides its inputs.
- The index is rebuilt on every change and swapped through a `watch`; replace or delete aborts that automation's in-progress run.
- One run per automation: a trigger while its `AbortHandle` isn't finished is ignored. So concurrent runs are bounded by the automation count.
- `if` is evaluated at the start of the run against the current snapshot, not in the dispatcher.
- Crossing (`above`/`below`) needs numeric old and new values on an available entity, so a restart (null -> value) doesn't fire. `to` fires when the value becomes equal; no test = any change to a non-null value. Numbers compare as f64.
- Loop guard: a run's commands and events get `cause` = trigger event id and depth = trigger depth + 1 (time triggers: 1). The dispatcher drops runs deeper than `MAX_DEPTH` with a warning; command-correlated state inherits the command's depth.
- Time: `when.time` and `if.time` use the `TZ` env (IANA name, default UTC) via `jiff` with its bundled tzdb, since distroless has no zoneinfo. The dispatcher wakes once a minute only while a time trigger exists; it only fires when local (date, minute) is later than the last fired, so the repeated DST hour doesn't fire twice.
- Run starts share a token bucket (burst 256, 128/s) so branching automations can't flood the hub; drops and too-deep chains are counted and logged at powers of two, keeping log I/O off the dispatch path.
- Plugin events carry no command id, so an event from a device that got an automation command in the last 10 s inherits that command's cause and depth (else a press -> event -> press loop would restart at 0). A real press in that window may count deeper.
- The plugin actor skips commands whose caller has gone (aborted run); a command already queued in the microseconds between delete and abort can still go out.
- The dispatcher exits, aborting runs, when the store's `watch` sender drops (router gone on shutdown), so the Hub and history can drain.
- A command step that errors or times out stops the run; one refused because the device or its integration is off (`RequestError::Disabled`) is skipped and the run continues. Re-enabling behaves like an outage ending: `to` and change triggers can fire once.
- Latency: `RUST_LOG=casona::automations=debug` logs `latency_us` from the dispatcher receiving the envelope to handing the command to the plugin actor.
