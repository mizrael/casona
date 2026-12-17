# Install another integration

The integrations in [the list](README.md) come with Casona. Any other integration is a container you add next to them. Casona keeps running while you add it; only the new container starts.

Only install integrations you trust. Each one runs with CPU and memory limits but can reach your network and the internet.

## You need

- The integration's id, for example `hello`.
- Its Compose file, from its author. It adds one service with that id under a profile of the same name, like the [Hello World example](../../plugins/examples/hello/compose.yml).

## Add it

In the install folder (`~/.local/share/casona` for a release install, `deploy/` for a source checkout):

```sh
./integration.sh add hello /path/to/hello/compose.yml
```

It creates the integration's account on the message broker (this is the approval: without it the integration can't connect), reloads the broker without restarting it and starts the container.

The integration appears under **Integrations** within seconds. Add accounts or devices from there as usual.

## Remove it

Remove its accounts in **Integrations** first, then:

```sh
./integration.sh remove hello /path/to/hello/compose.yml
```

It stops the container and deletes the integration's broker account, so it can't connect again. Accounts you didn't remove stay in Casona and show as down.

Built-in integrations can't be removed. Removing an account works for every integration; see [Removing an account](README.md#removing-an-account).
