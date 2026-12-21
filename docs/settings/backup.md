# Backup and restore

**Settings > System > Backup > Export** saves an encrypted `.casona` file. Choose a passphrase of at least 16 characters and keep it: without it the file can't be restored.

The file holds users and API tokens, rooms, device names, rooms and on/off switches, integrations that are off or uninstalled, dashboards, automations, integration connections, the Secure address and recognition settings. It doesn't hold the install's secrets, broker files, TLS certificate or voice pairing; keep `~/.local/share/casona` and the Docker volumes for those.

**Restore** is on the same page, or on the welcome screen of a fresh install. Pick the file, enter the passphrase, review what it contains, tap **Replace everything** and confirm in the dialog. It replaces everything, and built-in integrations are uninstalled or reinstalled to match the file. Casona keeps a snapshot of the old data; see the [deploy notes](../notes/deploy.md) to roll back.

Restore imports everything it can, even from a newer Casona, and ends on a report: what was imported, then warnings (skipped sections or fields, a newer file) and errors (items that were skipped). A file without a valid admin is refused.

Some connections may need [setting up again](../integrations/README.md#setting-a-connection-up-again) if their provider rotated a token since the export.

Format and checks: [backup notes](../notes/backup.md).
