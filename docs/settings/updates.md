# Updates

The **Updates** card at the bottom of **Settings > System** shows the running version and whether it's up to date.

- Tap the search button to check now. When a newer release is out, tap **Update to X**. If you haven't exported a [backup](backup.md) in the last day, Casona offers one first.
- The card shows each step, then the page reloads on the new version. If a step fails, Casona rolls back and shows why, with **Retry** when trying again can help.
- **Automatic updates** (off by default) installs new releases during the nightly check.

The release command installs only on a fresh host: rerunning it shows the address and setup code but never upgrades. Export a [backup](backup.md) before any upgrade.

From source: pull, rebuild, run `deploy/init.sh` again to create users for new built-in integrations, then `docker compose kill -s HUP mosquitto`. See [Run from source](../developers/README.md#run-from-source).
