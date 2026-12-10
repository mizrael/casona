# State

- Device id is the first 16 hex chars of SHA-256(`entry` \0 `key`): stable, no separator ambiguity, no `.` so entity ids stay `<device>.<key>`.
- Revision bumps once per applied update that changed something; all events from one update share it. Discrete events (`user.*`) carry the current revision without bumping.
- `device.changed` is emitted alongside `state.changed` so WS clients learn about added/removed devices without refetching.
- WS client subscribes to the broadcast before reading the snapshot, then drops state events with revision <= snapshot revision. On lag: `gap`, then a fresh snapshot.
- History writer is the only internal subscriber in M1; it batches up to 256 events per transaction. Retention purge runs hourly.
- Events deeper than 10 are dropped in the owner task.
