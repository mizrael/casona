# Getting started

From a fresh host to your first device.

## 1. Install

Check the [requirements](../README.md#install), then copy the command from the latest [release](https://github.com/mizrael/casona/releases) and run it in a terminal. It ends with something like:

```text
Casona: https://localhost:8443/first-run
sha256 Fingerprint=3F:A1:…:9C
Setup code: K7QF-9M2D-R4TX-B8NE
```

Casona lives in `~/.local/share/casona`. Keep that folder private and keep its Docker volumes. Rerun the same command any time to see the address and a current setup code. It never resets or upgrades an existing install.

No release yet, or you want to build it yourself? See [Run from source](developers/README.md#run-from-source).

## 2. Check the certificate

Open the printed address. On another device, use the host's LAN IP instead of `localhost`, for example `https://192.168.1.20:8443`.

Casona starts with its own certificate, so the browser warns you. Open the certificate details and compare its SHA-256 fingerprint with the one in the terminal. Continue only if they match.

## 3. Create admin or restore

<img src="images/first-run.webp" alt="Welcome screen with Create admin and Restore from backup" width="260"> <img src="images/create-admin.webp" alt="Create admin form with setup code, name and password" width="260"> <img src="images/restore.webp" alt="Restore step 1: backup file, setup code and passphrase" width="260">

- **Create admin**: enter the setup code, a name and a password of at least 12 characters. Then sign in.
- **Restore from backup**: pick a `.casona` [backup](settings/backup.md), enter the setup code and its passphrase, review what it contains and restore. Sign in with a restored account; no new admin needed.

The setup code works once. A restart makes a new one; rerun the install command to see it.

## 4. Secure address (optional)

<img src="images/secure-address.webp" alt="Secure address step 1: DuckDNS name and token" width="260">

Gives Casona a trusted `https://<name>.duckdns.org:8443` address, so phones and laptops open it without a warning. See [Secure address](settings/secure-address.md). **Skip for now** keeps the IP address; you can run it later from **Settings > System**.

## 5. First device

<img src="images/first-device.webp" alt="Integrations with 2 found and Add manually" width="260"> <img src="images/found.webp" alt="Found devices with add and ignore buttons" width="260">

Casona lists devices it found on your network. Tap one and follow the wizard, or choose **Add manually** and pick an integration. Each [integration guide](integrations/README.md) says what to prepare.

Docker Desktop on a Mac can't see LAN multicast, so nothing shows as found there. Add devices manually.

## Next

- [Using Casona](using/README.md): rooms, devices, dashboards, automations and voice.
- [Troubleshooting](troubleshooting.md).
