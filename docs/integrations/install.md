# Install another integration

The integrations in [the list](README.md) come with Casona. Any other integration is a container you add next to them. Casona keeps running while you add it; only the new container starts.

Only install integrations you trust. Each one runs with CPU and memory limits but can reach your network and the internet.

## Add it in the app

1. Open **Integrations** and tap **+**.
2. Paste the link to the integration's Compose file and tap **Next**.
3. Check the website and image, tap the website to see the full link, and tap **Compose file** to see exactly what Casona will run. Turn on **I trust this website** and **I trust this author** (the image's owner), then tap **Continue**.
4. Casona downloads the image, scans it for known vulnerabilities and starts it, showing each stage. You can leave the page: the [inbox](../using/notifications.md) shows the check and tells you when there is something to review. If the scan finds anything, or can't scan, it shows the list or the database date: tap **Install anyway** or **Cancel**. Each vulnerability links to its advisory. A clean scan installs without asking.
5. The integration's page opens. Add connections from there.

A check waits 10 minutes for your answer, even if you close the browser. After that it shows as expired for a day; tap **Check again** to start over.

When the author publishes a new version at the same link, an **Update** button appears on the integration's page (checked at most once a day). Updates are scanned too.

To see who made it, its version, licence and homepage, open the integration and tap **ⓘ**. For integrations installed in the app, **Info** also shows the website and author you trusted, the image digest and the install date.

To remove it, open the integration and tap **Uninstall**, here or on its **Info** page. The confirmation shows how many connections and devices go with it, and the dashboards and automations that use them. Dashboards and automations stay; their widgets and steps for those devices stop working.

Built-in integrations (Tapo, Mysa, Resideo, ESPHome and Neon Clock) uninstall the same way. Their container stops and stays stopped through restarts and updates. To bring one back, tap **+** in **Integrations** and tap it at the top of the page.

The **+** button shows only when Casona can reach Docker (Docker Desktop, or Linux with Docker; see the [deploy notes](../notes/deploy.md)). The commands below always work.

## Add it from a link

The author gives you a link to a Compose file. In the install folder (`~/.local/share/casona` for a release install, `deploy/` for a source checkout):

```sh
./integration.sh add https://example.com/hello/compose.yml
```

It needs `jq` (built into macOS 15; on Linux, `sudo apt install jq`). It accepts only `https://` links and refuses files that ask for more than one locked-down container on Casona's message network, such as host folders, extra privileges or host networking. It prints the Compose file it will run, then asks whether you trust where it came from and who published the image:

```text
Source: https://example.com/hello/compose.yml
Image: ghcr.io/acme/hello@sha256:0123…
Trust this website: example.com? [y/N]
Trust this author: acme? [y/N]
```

The website is where the file came from. The author is the image's owner on its registry (with the registry, unless it's GitHub, Docker Hub, Quay, GitLab or Codeberg), because the image is the code that runs. Both answers must be yes. Casona doesn't verify who they are: answer `y` only if you trust them to run code on your network.

It then downloads the image and scans it for known vulnerabilities. If it finds any, or can't scan, it asks again:

```text
Critical 0, high 2, medium 5, low 9, fixable 4: openssl 3.0.2, zlib 1.2.11
CVE-2024-0001 https://example.com/advisories/CVE-2024-0001
CVE-2024-0002 https://example.com/advisories/CVE-2024-0002
Install anyway? [y/N]
```

From a script, pass `--trust` and, to install despite findings, `--accept-findings`. Without them it stops instead of asking.

To upgrade, run the same command again: it asks `Update hello?` and scans the new image. If the link or the image's repository changed, it refuses; remove the integration and add it again to trust the new source.

## Add it from a file

For an integration you build yourself, pass its id, for example `hello`, and its Compose file. The file adds one service with that id under a profile of the same name, like the [Hello World example](../../plugins/examples/hello/compose.yml). It isn't checked: use only files you wrote or reviewed.

```sh
./integration.sh add hello /path/to/hello/compose.yml
```

Either way, it creates the integration's user on the message broker (this is the approval: without it the integration can't connect), reloads the broker without restarting it and starts the container.

The integration appears under **Integrations** within seconds. Add connections from there as usual.

## Remove it

Remove its connections in **Integrations** first, then:

```sh
./integration.sh remove hello
```

If you added it from a file, pass the file too: `./integration.sh remove hello /path/to/hello/compose.yml`.

It stops the container, deletes the broker user so the integration can't connect again, and forgets that you trusted its author. Connections you didn't remove stay in Casona and show as down.

Built-in integrations are removed from the app only; `integration.sh` refuses them. Removing a connection works for every integration; see [Removing a connection](README.md#removing-a-connection).
