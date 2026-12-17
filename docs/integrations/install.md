# Install another integration

The integrations in [the list](README.md) come with Casona. Any other integration is a container you add next to them. Casona keeps running while you add it; nothing restarts except the new container.

Only install integrations you trust. Each one runs with CPU and memory limits but can reach your network and the internet.

## You need

- The integration's id, for example `hello`.
- Its Compose file, from its author. It adds one service under a profile with the same id, like the [Hello World example](../../plugins/examples/hello/compose.yml).

## Steps

Run these in the install folder: `~/.local/share/casona` for a release install, `deploy/` for a source checkout.

```sh
./mqtt-user.sh hello
docker compose kill -s HUP mosquitto
docker compose -f docker-compose.yml -f /path/to/hello/compose.yml --profile hello up -d hello
```

1. `mqtt-user.sh` creates the integration's account on the message broker. This is the approval: without it the integration can't connect.
2. The `HUP` signal makes the broker reload its accounts without restarting.
3. `up` starts only the new container.

The integration appears under **Integrations** within seconds. Add accounts or devices from there as usual.

## Remove it

```sh
docker compose -f docker-compose.yml -f /path/to/hello/compose.yml --profile hello rm -sf hello
```

Remove its accounts in **Integrations** first.
