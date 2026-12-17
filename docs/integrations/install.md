# Install another integration

The integrations in [the list](README.md) come with Casona. Any other integration is a container you add next to them. Casona keeps running while you add it; only the new container starts.

Only install integrations you trust. Each one runs with CPU and memory limits but can reach your network and the internet.

## Add it from a link

The author gives you a link to a Compose file. In the install folder (`~/.local/share/casona` for a release install, `deploy/` for a source checkout):

```sh
./integration.sh add https://example.com/hello/compose.yml
```

It needs `jq` (built into macOS 15; on Linux, `sudo apt install jq`). It accepts only `https://` links and refuses files that ask for more than one locked-down container on Casona's message network, such as host folders, extra privileges or host networking. Then it asks whether you trust the author:

```text
Source: https://example.com/hello/compose.yml
Image: ghcr.io/example/hello@sha256:0123…
Trust example.com and install hello? [y/N]
```

The author is the account on GitHub, GitLab or Codeberg, otherwise the website. Casona doesn't verify who they are: answer `y` only if you trust them to run code on your network.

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

Built-in integrations can't be removed. Removing a connection works for every integration; see [Removing a connection](README.md#removing-a-connection).
