# State

- `Device.enabled` is effective: its label's `enabled` and its plugin not in `disabled_plugins` (both held in the snapshot). An off device has unavailable entities with `null` state, and `set_state` for it is dropped in the owner task, so start buffers and late messages can't leak through. Toggles emit `device.changed`/`state.changed`; no new event type.
- `Hub::sync` waits until earlier updates are applied; toggles use it so their `PATCH` answers after the hub changed.
- Device id is the first 16 hex chars of SHA-256(`entry` \0 `key`): stable, no separator ambiguity, no `.` so entity ids stay `<device>.<key>`.
- Revision bumps once per applied update that changed something; all events from one update share it. Discrete events (`user.*`) carry the current revision without bumping.
- `device.changed` is emitted alongside `state.changed` so WS clients learn about added/removed devices without refetching.
- WS client subscribes to the broadcast before reading the snapshot, then drops state events with revision <= snapshot revision. On lag: `gap`, then a fresh snapshot.
- `state.changed` carries the full old/new entity, so clients can apply additions and metadata changes.
- `subscribe` swaps the filter and sends a fresh snapshot but keeps the broadcast receiver, so queued discrete events are not lost.
- `gap` does not wait for history to commit; lag means >1024 events behind, so missed ones are almost always already written.
- Internal subscribers: the automations dispatcher (first) and the history writer. History batches up to 256 events per transaction and retries a failed batch with backoff (stalling the bus rather than dropping). On shutdown core waits up to 10 s for it to drain. Retention purge runs hourly.
- Events deeper than 10 are dropped in the owner task.
- `Update::RoomDeleted(id)` clears that room from stored labels and devices in one update (one `device.changed` per affected device).
