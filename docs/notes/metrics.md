# Performance

- Linux totals include all workloads visible in `/proc`. Docker Desktop reports its Linux VM, not macOS or Windows. Private cgroup v2 reports CPU in cores and charged memory including cache, never a guessed share per device.
- Core counts validated messages, not changes. A device can be quiet while its integration still polls it. SDK counters are self-reported; never repeat an SDK sample into a missing interval.
- `metrics.db` is separate from hub data and backups. One writer accepts two queued intervals; failure leaves gaps, never stalls the device bus. Store IDs and numbers only. Admin reads return up to 120 UTC-aligned bars per series.
- Store 30 s for 1 h, 5 min through 24 h, 30 min through 7 days and hourly through 30 days. Sum counter deltas, weight gauges by measured duration and keep maxima and coverage. Missing buckets aren't zeros.
- Keep 1, 7 or 30 days (default 30). Retire oldest data early near the 256 MiB page limit. Allocated pages include reusable free pages; the WAL is separate. No automatic `VACUUM`.
- Shortening retention and clearing history require confirmation. Clearing invalidates queued batches, not current readings, retention, event history or settings.
