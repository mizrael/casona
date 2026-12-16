import asyncio
import logging
import time
from collections import defaultdict
from collections.abc import Awaitable, Callable
from contextlib import suppress
from functools import partial
from importlib.metadata import version
from typing import Any

from aioesphomeapi import (
    APIClient,
    ButtonInfo,
    EntityInfo,
    EntityState,
    Event,
    EventInfo,
    InvalidEncryptionKeyAPIError,
    LightInfo,
    ReconnectLogic,
    SwitchInfo,
)
from casona_plugin import Device, Done, Form, Hub, Plugin, PluginError, Problem

from casona_esphome.mapping import entity_keys, to_device, to_entity, to_value

log = logging.getLogger("casona_esphome")

DEFAULT_PORT = 6053
SETUP_TIMEOUT = 15.0
START_TIMEOUT = 10.0
STATES_TIMEOUT = 5.0
COMMAND_WINDOW = 5.0
MAX_PUBLICATIONS = 256
CLIENT_INFO = "casona"
CANNOT_REACH = "Cannot reach the node"
SIGN_IN_REFUSED = "Sign-in refused: set the node up again"

MANIFEST = {
    "version": version("casona-esphome"),
    "setup": {
        "type": "object",
        "properties": {
            "host": {"type": "string", "minLength": 1},
            "port": {"type": "integer", "minimum": 1, "maximum": 65535, "default": DEFAULT_PORT},
            "encryption_key": {"type": "string", "minLength": 1},
        },
        "required": ["host", "encryption_key"],
    },
    "events": {
        "event": {
            "type": "object",
            "properties": {"event_type": {"type": "string"}},
            "required": ["event_type"],
            "additionalProperties": False,
        }
    },
}


def _client(data: dict[str, Any]) -> APIClient:
    return APIClient(
        data["host"],
        int(data.get("port", DEFAULT_PORT)),
        None,
        noise_psk=data["encryption_key"],
        client_info=CLIENT_INFO,
    )


Publication = Callable[[], Awaitable[None]]


Failure = dict[str, Any]


def _failure(error: Exception, data: dict[str, Any]) -> Failure:
    reason = "wrong_credentials" if isinstance(error, InvalidEncryptionKeyAPIError) else "connection_lost"
    if isinstance(error, TimeoutError):
        reason = "timeout"
    return {
        "reason": reason,
        "code": type(error).__name__[:31],
        "details": {k: data[k] for k in ("host", "port") if data.get(k) is not None},
    }


def _problem(error: Exception, data: dict[str, Any]) -> tuple[str, str, Failure]:
    if isinstance(error, InvalidEncryptionKeyAPIError):
        return "error", SIGN_IN_REFUSED, _failure(error, data)
    return "warning", CANNOT_REACH, _failure(error, data)


class Node:
    def __init__(self, hub: Hub, entry: str, data: dict[str, Any]):
        self.hub = hub
        self.entry = entry
        self.data = data
        self.client = _client(data)
        self.logic = ReconnectLogic(
            client=self.client,
            on_connect=self._on_connect,
            on_disconnect=self._on_disconnect,
            on_connect_error=self._on_connect_error,
            zeroconf_wake=False,
        )
        self.device: Device | None = None
        self.infos: dict[str, EntityInfo] = {}
        self.keys: dict[tuple[int, int], str] = {}
        self.events: dict[tuple[int, int], str] = {}
        self.values: dict[str, Any] = {}
        self.expected: set[str] = set()
        self.commands: dict[str, tuple[str, float]] = {}
        self.connected = False
        self.announced = False
        self.stopped = False
        self.generation = 0
        self.ready = asyncio.Event()
        self.states_changed = asyncio.Event()
        self.queue: asyncio.Queue[tuple[Publication, asyncio.Future[None] | None]] = asyncio.Queue(MAX_PUBLICATIONS)
        self.dropped = 0
        self.writer: asyncio.Task[None] | None = None
        self.problem = Problem(hub, entry)
        self.error: tuple[str, str, Failure] = ("warning", CANNOT_REACH, {"reason": "timeout"})

    async def start(self) -> None:
        self.writer = asyncio.create_task(self._write())
        await self.logic.start()

    async def stop(self) -> None:
        self.stopped = True
        self.announced = False
        if self.writer is not None:
            self.writer.cancel()
        await self.logic.stop()
        await self.client.disconnect()

    async def snapshot(self, request: str | None) -> None:
        if self.stopped:
            raise PluginError("Entry stopped")
        future = asyncio.get_running_loop().create_future()
        self._enqueue(partial(self._snapshot, request), future)
        await future

    def command(self, device: str, entity: str, name: str, request: str) -> None:
        info = self.infos.get(entity)
        if self.device is None or device != self.device.key or info is None:
            raise PluginError("Unknown entity", reason="unsupported", code="unknown_entity")
        if not self.connected:
            raise PluginError("The node is unavailable", reason="connection_lost", code="disconnected")
        match info, name:
            case SwitchInfo(), "turn_on" | "turn_off":
                self.client.switch_command(info.key, name == "turn_on", device_id=info.device_id)
            case LightInfo(), "turn_on" | "turn_off":
                self.client.light_command(info.key, state=name == "turn_on", device_id=info.device_id)
            case ButtonInfo(), "press":
                self.client.button_command(info.key, device_id=info.device_id)
            case _:
                raise PluginError("Unknown command", reason="unsupported", code="unknown_command")
        self.commands[entity] = (request, time.monotonic() + COMMAND_WINDOW)

    def _enqueue(self, publication: Publication, future: asyncio.Future[None] | None = None) -> None:
        if self.stopped:
            return
        try:
            self.queue.put_nowait((publication, future))
        except asyncio.QueueFull:
            if future is not None:
                future.set_exception(PluginError("Busy"))
                return
            self.dropped += 1
            if self.dropped.bit_count() == 1:
                log.warning("entry %s: publication queue full, dropped=%d", self.entry, self.dropped)

    async def _write(self) -> None:
        while True:
            if self.queue.empty() and self.dropped:
                self.dropped = 0
                self._enqueue(partial(self._snapshot, None))
            publication, future = await self.queue.get()
            try:
                await publication()
            except Exception as error:  # noqa: BLE001
                if future is not None:
                    future.set_exception(error)
                else:
                    log.warning("entry %s: publish failed (%s)", self.entry, type(error).__name__)
                continue
            if future is not None:
                future.set_result(None)

    async def _snapshot(self, request: str | None) -> None:
        device = self.device
        if device is None:
            return
        await self.hub.publish_devices(self.entry, [device], request)
        for entity in device.entities:
            value = self.values.get(entity.key) if self.connected else None
            await self.hub.publish_state(self.entry, device.key, entity.key, value, self.connected, request)

    async def _unavailable(self, device: Device) -> None:
        for entity in device.entities:
            await self.hub.publish_state(self.entry, device.key, entity.key, None, False)

    def _command_request(self, key: str) -> str | None:
        request, until = self.commands.pop(key, (None, 0.0))
        return request if until > time.monotonic() else None

    async def _on_connect(self) -> None:
        generation = self.generation
        device_info, infos, _ = await self.client.device_info_and_list_entities()
        keys = entity_keys(infos)
        self.infos, self.keys, self.events, self.values, self.commands = {}, {}, {}, {}, {}
        entities = []
        for info in infos:
            ref = (info.device_id, info.key)
            key = keys.get(ref)
            if key is None:
                continue
            if isinstance(info, EventInfo):
                self.events[ref] = key
                continue
            entity = to_entity(info, key)
            if entity is None:
                continue
            self.infos[key] = info
            self.keys[ref] = key
            entities.append(entity)
        device = to_device(device_info, entities)
        self.expected = {e.key for e in entities if e.kind != "button"}
        self.connected = True
        self.client.subscribe_states(self._on_state)
        with suppress(TimeoutError):
            async with asyncio.timeout(STATES_TIMEOUT):
                while self._current(generation) and not self.expected <= self.values.keys():
                    self.states_changed.clear()
                    await self.states_changed.wait()
        if not self._current(generation):
            return
        self.device = device
        self.ready.set()
        log.info("entry %s: node connected", self.entry)
        if self.announced:
            self._enqueue(partial(self._snapshot, None))
            self._enqueue(self.problem.clear)

    async def _on_connect_error(self, error: Exception) -> None:
        log.info("entry %s: cannot connect (%s)", self.entry, type(error).__name__)
        self.error = _problem(error, self.data)
        if self.announced:
            level, message, failure = self.error
            self._enqueue(partial(self.problem.report, level, message, **failure))

    async def _on_disconnect(self, expected_disconnect: bool) -> None:
        self.generation += 1
        self.connected = False
        self.ready.clear()
        self.states_changed.set()
        log.info("entry %s: node disconnected", self.entry)
        if self.announced and self.device is not None:
            self._enqueue(partial(self._unavailable, self.device))

    def _current(self, generation: int) -> bool:
        return self.connected and not self.stopped and generation == self.generation

    def _on_state(self, state: EntityState) -> None:
        if self.stopped:
            return
        ref = (state.device_id, state.key)
        device = self.device if self.announced and self.ready.is_set() else None
        if isinstance(state, Event) and ref in self.events:
            if device is not None:
                data = {"event_type": state.event_type}
                self._enqueue(partial(self.hub.fire, self.entry, "event", data, device.key, self.events[ref]))
            return
        key = self.keys.get(ref)
        if key is None:
            return
        value = to_value(state)
        self.values[key] = value
        self.states_changed.set()
        if device is not None:
            request = self._command_request(key)
            self._enqueue(partial(self.hub.publish_state, self.entry, device.key, key, value, True, request))


class EsphomePlugin(Plugin):
    manifest = MANIFEST

    def __init__(self) -> None:
        self.nodes: dict[str, Node] = {}
        self.locks: defaultdict[str, asyncio.Lock] = defaultdict(asyncio.Lock)

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Form | Done:
        try:
            data = {
                "host": str(data["host"]),
                "port": int(data.get("port", DEFAULT_PORT)),
                "encryption_key": str(data["encryption_key"]),
            }
        except KeyError, TypeError, ValueError:
            raise PluginError("Host and encryption key are required") from None
        client = _client(data)
        try:
            async with asyncio.timeout(SETUP_TIMEOUT):
                await client.connect(login=True, log_errors=False)
                info = await client.device_info()
        except InvalidEncryptionKeyAPIError as error:
            raise PluginError("Sign-in refused: wrong encryption key", **_failure(error, data)) from None
        except Exception as error:  # noqa: BLE001
            log.info("setup: cannot reach node (%s)", type(error).__name__)
            raise PluginError(CANNOT_REACH, **_failure(error, data)) from None
        finally:
            await client.disconnect()
        return Done(title=info.friendly_name or info.name, data=data)

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        async with self.locks[entry]:
            node = self.nodes.get(entry)
            created = node is None or node.data != data
            if node is not None and created:
                await self._stop(entry)
            if node is None or created:
                node = Node(self.hub, entry, data)
                self.nodes[entry] = node
                await node.start()
        with suppress(TimeoutError):
            await asyncio.wait_for(node.ready.wait(), START_TIMEOUT)
        async with self.locks[entry]:
            if self.nodes.get(entry) is not node:
                raise PluginError("Start superseded")
            if node.device is None:
                if created:
                    await self._stop(entry)
                raise PluginError(node.error[1], **node.error[2])
            node.announced = True
            await node.snapshot(request)

    async def stop(self, entry: str) -> None:
        async with self.locks[entry]:
            await self._stop(entry)

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        node = self.nodes.get(entry)
        if node is None:
            raise PluginError("Entry not started")
        node.command(device, entity, name, request)

    async def _stop(self, entry: str) -> None:
        node = self.nodes.pop(entry, None)
        if node is not None:
            await node.stop()
