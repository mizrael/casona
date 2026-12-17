# Updates

**Settings > System** shows the running version.

The release command installs only on a fresh host: rerunning it shows the address and setup code but never upgrades. Export a [backup](backup.md) before any upgrade.

From source: pull, rebuild, run `deploy/init.sh` again to create users for new built-in integrations, then `docker compose kill -s HUP mosquitto`. See [Run from source](../developers/README.md#run-from-source).
