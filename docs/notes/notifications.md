# Notifications

- Same shape as Found: one SQLite table (migration 0020), one writer task, a `watch` of `{admin, all}` counts. Every change goes through the writer; cascades would skip the recount.
- Rows are unique per `(source, key)`. A post with the same level, text, audience and target only touches `seen` (at most hourly); any change rewrites it and clears `dismissed`. Clear deletes. Dismiss keeps the row so an identical re-post stays hidden.
- Expiry: the hourly purge deletes rows not posted for 30 days and rows whose entry is gone (deleting an entry or uninstalling also forgets them at once). Not in backups: they describe the live system.
- Core rows (`source = core`) are deleted at startup, except `update.result` (posted once per update); core sources re-post from their own state. Core posts and clears go on an unbounded channel the writer's biased `select!` reads first, so a plugin burst can't delay them.
- Counts: after each change the writer hashes `(id, audience, changed)` of visible rows per audience and bumps only the revisions that changed, so user sockets never hear of admin-only rows. The first count after startup sets counts without a revision.
- MQTT `notify`: core subscribes with Retain As Published and Retain Handling 2, then drops retained messages. Per plugin: ≤ 1 KiB, token bucket burst 10 at 0.1/s in the MQTT loop (one `rate_limit` log per streak, at most hourly), then `try_send` into a 64-slot channel.
- The writer drops posts from plugins that are off or not listed, checks `entry` belongs to the plugin, caps 5 rows per plugin (dismissed included) and 256 plugin rows in total. Drops log `Notification dropped` with code `invalid`, `too_many` or `rate_limit`.
- Titles: logs' `clean()` plus ≤ 100 characters and no `://` or `www.`. `{en, it?}` or a string; the web shows the reader's language, else `en`. Core rows carry a `code` and `args` the web translates instead.
- Plugins never send a path: `device` links to `/device/<id>` (derived from entry and key), else admin rows link to `/integrations/<plugin>`, else no link.
- Updates: `update` (available, info) and `update.result` (done, info; failed, error) link to the Update screen; core posts the result once per update transaction.
- Install checks: `installs::sync` derives one `install.<id>` notice per integration from the in-memory flows (running, findings, failed, expired; running wins) after each status change and every 30 s for expiry. Links go to the flow, which only the admin who started it can open.
