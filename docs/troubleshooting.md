# Troubleshooting

Start with **Settings > System > Logs**. It opens on **Warnings**; pick **All** for info lines. Tap a line for details and related entries.

| Problem | What to do |
|---|---|
| Lost the setup code | Rerun the install command, or `docker compose exec core /casona setup-code` in the install folder. A restart makes a new one. |
| Browser warns about the certificate | Expected until you set up a [Secure address](settings/secure-address.md). Compare the fingerprint with the install output first. |
| Nothing shows as found | Docker Desktop on a Mac can't see LAN multicast. Add devices manually. |
| **Add** is missing on an integration | The integration is offline or turned off. Wait until it shows again, or turn it on. |
| A device is unavailable | Check it has power and network, and that its IP didn't change. |
| A device or integration shows **Off** | It's turned off. An admin turns a device back on from its page or with **Use this device** in Edit, and an integration with **Use** on its **About** tab. |
| An error says "set ... up again" | [Set the connection up again](integrations/README.md#setting-a-connection-up-again). |
| Secure address isn't reachable | See [If the name isn't reachable](settings/secure-address.md#if-the-name-isnt-reachable). |

Messages per integration: [common messages](integrations/README.md#messages-common-to-every-integration) and each [integration guide](integrations/README.md).
