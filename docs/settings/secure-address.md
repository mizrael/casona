# Secure address

Gives Casona an address such as `https://demo.duckdns.org:8443` that phones and laptops at home open with no warning and nothing installed. It uses a free DuckDNS name that points at Casona's address on your home network, and a Let's Encrypt certificate that Casona renews on its own. Nothing is opened to the internet, and Casona's IP address keeps working as before.

## Before you start

1. Create a DuckDNS account only for Casona at [duckdns.org](https://www.duckdns.org) (sign in with one of the listed providers). The token controls every name on that account, so don't use the account for anything else.
2. Add a name under **domains**, for example `home`. It becomes `demo.duckdns.org`.
3. Copy the **token** shown at the top of the page.
4. Give the machine running Casona a fixed IP address with a DHCP reservation in your router.

## Run the step

Open Casona in a browser, for example at its IP address such as `https://192.168.1.20:8443`. The step runs during first setup, or from **Settings > System > Secure address**.

1. **Name**: the name you added, without `.duckdns.org`. **DuckDNS token**: the token you copied. Tap **Next**; Casona checks the token with DuckDNS.
2. **LAN IP**: Casona's address on your home network, filled in for you. Check it and tap **Next**.
3. Casona points the name at that IP and gets the certificate. This takes about two minutes. Then your browser checks it can reach Casona at the new name.
4. Tap **Open** to move to the new address and sign in there. Bookmark it, and use it on your other devices.

**Skip for now** leaves Casona on its IP address; run the step later from Settings.

## If the name isn't reachable

Some routers block public names that point at home addresses ("DNS rebind protection"). The step then shows a line for your router. Allow the name there, then tap **Retry**:

- dnsmasq or OpenWrt: add the line shown, `rebind-domain-ok=/demo.duckdns.org/`, to the DNS settings.
- pfSense or OPNsense (Unbound): add the name as a private domain, `private-domain: "demo.duckdns.org"`.
- FRITZ!Box: **Home Network > Network > Network Settings > DNS rebind protection**, add the name.

A phone or laptop with its own DNS (Private DNS, a VPN) may also need the name allowed there.

## Messages

| Message | Meaning | What to do |
|---|---|---|
| `DuckDNS refused the name or token` | The token is wrong or the name isn't on that DuckDNS account. | Copy the token again and check the name. |
| `Invalid name`, `Invalid token`, `Not a LAN IP` | The field doesn't look right: the name uses only `a-z`, `0-9` and `-`, the token is the long code from duckdns.org, the IP is on your home network (`192.168.x.x`, `10.x.x.x` or `172.16-31.x.x`). | Fix the highlighted field. |
| `No answer` | Casona didn't answer. | Check it's running, then tap **Retry**. |
| `DuckDNS unavailable` | Casona couldn't reach DuckDNS. | Check Casona's internet connection and retry. |
| `Certificate failed` | Let's Encrypt didn't issue the certificate. | Retry in a few minutes. **Settings > System > Logs** shows the details. Casona also retries on its own. |
| `<name> not reachable from this browser` | Your network or device doesn't resolve the name to Casona. | See above, then **Retry**. |
| `Certificate renewal failed` (log) | A renewal attempt failed. | Casona retries every few hours; the current certificate stays valid for weeks. |
| `Certificate expires in N days` (log) | Renewals keep failing. | Check DuckDNS and the token; run the step again if needed. |

## Moving Casona or changing the token

- New machine: export the settings on the old one and restore them on the new one. The name and token come along; run the step with the new IP (Casona skips it on its own when the name already reaches the new machine). Devices keep using the same address.
- New IP on the same machine: run the step again from Settings.
- If the token leaks, recreate it on duckdns.org and run the step again with the new one.
- The name is public in certificate logs, and the DNS record shows your home IP, which is private and unreachable from outside.
