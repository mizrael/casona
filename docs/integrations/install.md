# Install another integration

The integrations in [the list](README.md) come with Casona. Any other integration is a container you add next to them. Casona keeps running while you add it; only the new container starts.

Only install integrations you trust. Each one runs with CPU and memory limits but can reach your network and the internet.

## Add it from a link

The integration's author gives you a link to its Compose file. In the install folder (`~/.local/share/casona` for a release install, `deploy/` for a source checkout):

```sh
./integration.sh add https://example.com/hello/compose.yml
```

It needs `jq` (built into macOS 15; on Linux, `sudo apt install jq`). It accepts only `https://` links, checks the file and shows the integration's id and image digest:

```text
Integration: hello
Image: ghcr.io/example/hello
Digest: sha256:0123…
Install it? [y/N]
```

Answer `y` to install. Without a terminal, for example from a script, it installs without asking. It refuses files that ask for more than one locked-down container on Casona's message network, for example host folders, extra privileges or host networking.

To upgrade, run the same command with the link to the new version. It shows the image it replaces.

## Add it from a file

For an integration you build yourself, you need its id, for example `hello`, and its Compose file. It adds one service with that id under a profile of the same name, like the [Hello World example](../../plugins/examples/hello/compose.yml). This file is not checked, so only use files you wrote or reviewed.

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

It stops the container and deletes the integration's broker user, so it can't connect again. Connections you didn't remove stay in Casona and show as down.

Built-in integrations can't be removed. Removing a connection works for every integration; see [Removing a connection](README.md#removing-a-connection).
