# Discovery

- `discovery` uses `network_mode: host`: mDNS and WS-Discovery are multicast and don't cross bridge networks. On Docker Desktop the "host" is the Linux VM: it sees the compose bridges but not the Mac's LAN.
- It reaches Mosquitto at `127.0.0.1:1884`. That listener has its own `passwd-discovery` and `acl-discovery` (`per_listener_settings true`, deprecated in Mosquitto 2.1 but still the only way to give one listener its own password file and ACL with the bundled options), `max_connections 2`. `mqtt-user.sh discovery` writes `passwd-discovery`.
- It uses aiomqtt directly, like the SDK, not the SDK's plugin runner: it has no manifest, status or requests.
- TP-Link discovery uses python-kasa's credential-free `on_discovered_raw`. Announce `SMART.IPCAMERA`, `SMART.TAPOPLUG`, `SMART.TAPOHUB`, HS220 `SMART.KASASWITCH` and legacy HS220/HS103 `IOT.SMARTPLUGSWITCH` on 9999. The plugin checks capabilities at setup and legacy models on reconnect.
- WS-Discovery replies are parsed with defusedxml (no entities, no DTD tricks); the address is the UDP sender, not the advertised `XAddrs`.
- It re-announces every 5 minutes and on reconnect, but only mDNS services still advertised and scan results seen in the last 15 minutes; it remembers at most 256 sightings and caps concurrent mDNS lookups at 32.
- Core: `found.rs` validates and stores; the MQTT loop `try_send`s into a 256-slot channel, so a flood never stalls plugin traffic. A token bucket (burst 50, 5/s) runs before parsing.
- Address must be a private, link-local or ULA IP literal: the plugin containers can't resolve `.local`, and a public address would let a LAN spoofer steer setup off-site.
- Rows: `found(plugin, ident, state new|ignored|added)`. Ignored and added rows stay and are never rewritten by sightings; new rows are capped at 64 and dropped after 24 h unseen. An unchanged sighting writes `last_seen` at most once an hour.
- Shown = new, plugin online, no device with that `(plugin, key)`. Recomputed on change and every 5 s (plugin online changes have no event), with one pass over the devices under the hub lock. Admin WebSockets get `{count, revision}`; the revision changes whenever a shown card changes, so the Found screen refetches even when the count doesn't.
- `POST /plugins/{id}/setup {found, address}` overwrites the form's prefilled keys (`host`) from the stored row; the browser can't choose the address, and a 409 stops setup if a sighting moved it since the admin saw it. `done` claims the row (`new` → `added`) before creating the entry, so two tabs can't add the same device; a failed create reopens it.
- A Tapo camera seen by both ONVIF and TP-Link discovery ends up as one row keyed by MAC, whichever answers first.
- Ignore has no CSRF token, like every other cookie-authenticated endpoint: the `SameSite=Strict` session cookie is the defence.
- Dev: ESPHome's `host` platform doesn't send mDNS, so `docker-compose.dev.yml` runs `plugins/esphome/dev/announce.py` in each sim node's network namespace. `dev-seed.sh` sets up only `sim-node`; `Sim Node 2` stays to be found.
