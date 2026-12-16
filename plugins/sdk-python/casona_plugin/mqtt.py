import asyncio
import logging
import os
import signal
from contextlib import suppress
from pathlib import Path

import aiomqtt
from paho.mqtt.packettypes import PacketTypes
from paho.mqtt.properties import Properties
from paho.mqtt.subscribeoptions import SubscribeOptions

from casona_plugin.hub import Hub, Plugin, PublishError
from casona_plugin.metrics import report

log = logging.getLogger("casona_plugin")

MAX_BACKOFF = 30.0


class _Connection:
    def __init__(self) -> None:
        self.client: aiomqtt.Client | None = None

    async def publish(
        self,
        topic: str,
        payload: bytes,
        *,
        retain: bool = False,
        response_topic: str | None = None,
        correlation: bytes | None = None,
        expiry: int | None = None,
    ) -> None:
        client = self.client
        if client is None:
            raise PublishError("not connected")
        properties = Properties(PacketTypes.PUBLISH)
        if response_topic is not None:
            properties.ResponseTopic = response_topic
        if correlation is not None:
            properties.CorrelationData = correlation
        if expiry is not None:
            properties.MessageExpiryInterval = expiry
        try:
            await client.publish(topic, payload, qos=1, retain=retain, properties=properties)
        except aiomqtt.MqttError as error:
            raise PublishError(str(error)) from None


async def _receive(client: aiomqtt.Client, hub: Hub) -> None:
    tasks: set[asyncio.Task[None]] = set()
    async for message in client.messages:
        properties = message.properties
        if message.topic.value.startswith(f"hub/plugins/{hub.plugin_id}/reply/"):
            await hub.dispatch(message.topic.value, bytes(message.payload))
            continue
        if len(tasks) >= 128:
            log.warning("request queue full")
            continue
        task = asyncio.create_task(
            hub.dispatch(
                message.topic.value,
                bytes(message.payload),
                getattr(properties, "ResponseTopic", None),
                getattr(properties, "CorrelationData", None),
            )
        )
        tasks.add(task)
        task.add_done_callback(tasks.discard)


async def _session(client: aiomqtt.Client, hub: Hub, connection: _Connection, stopping: asyncio.Event) -> None:
    for topic in hub.subscriptions:
        await client.subscribe(topic, options=SubscribeOptions(qos=1, noLocal=True))
    connection.client = client
    await hub.announce()
    log.info("connected as %s", hub.plugin_id)
    receiver = asyncio.create_task(_receive(client, hub))
    stopper = asyncio.create_task(stopping.wait())
    metrics = asyncio.create_task(report(client, hub))
    try:
        await asyncio.wait({receiver, stopper}, return_when=asyncio.FIRST_COMPLETED)
    finally:
        stopper.cancel()
        metrics.cancel()
        with suppress(asyncio.CancelledError):
            await metrics
    if receiver.done():
        error = receiver.exception()
        if error is not None and not isinstance(error, (aiomqtt.MqttError, PublishError)):
            with suppress(Exception):
                await client.publish(hub.status_topic, b"crashed", qos=1, retain=True)
        receiver.result()
        return
    receiver.cancel()
    with suppress(asyncio.CancelledError):
        await receiver
    await client.publish(hub.status_topic, b"offline", qos=1, retain=True)


async def run(plugin: Plugin, default_id: str) -> None:
    plugin_id = os.environ.get("CASONA_PLUGIN_ID", default_id)
    host = os.environ.get("CASONA_MQTT_HOST", "mosquitto")
    port = int(os.environ.get("CASONA_MQTT_PORT", "1883"))
    password = Path(os.environ.get("CASONA_MQTT_PASSWORD_FILE", "/run/secrets/mqtt_password")).read_text().strip()
    connection = _Connection()
    hub = Hub(plugin_id, plugin, connection.publish)
    stopping = asyncio.Event()
    loop = asyncio.get_running_loop()
    for sig in (signal.SIGTERM, signal.SIGINT):
        loop.add_signal_handler(sig, stopping.set)
    backoff = 1.0
    while not stopping.is_set():
        try:
            async with aiomqtt.Client(
                host,
                port,
                username=plugin_id,
                password=password,
                identifier=f"casona-plugin-{plugin_id}",
                protocol=aiomqtt.ProtocolVersion.V5,
                max_queued_incoming_messages=256,
                max_queued_outgoing_messages=256,
                will=aiomqtt.Will(hub.status_topic, b"lost", qos=1, retain=True),
            ) as client:
                backoff = 1.0
                await _session(client, hub, connection, stopping)
        except (aiomqtt.MqttError, PublishError) as error:
            log.warning("mqtt connection lost (%s), reconnecting in %.0fs", error, backoff)
        finally:
            connection.client = None
        if not stopping.is_set():
            with suppress(TimeoutError):
                await asyncio.wait_for(stopping.wait(), backoff)
            backoff = min(backoff * 2, MAX_BACKOFF)
    log.info("stopped")
