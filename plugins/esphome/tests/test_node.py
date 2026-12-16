import asyncio
import json

import pytest
from aioesphomeapi import (
    DeviceInfo,
    Event,
    EventInfo,
    InvalidEncryptionKeyAPIError,
    SensorInfo,
    SensorState,
    SocketAPIError,
    SwitchInfo,
    SwitchState,
)
from casona_plugin import Hub, PluginError

import casona_esphome.plugin as plugin_module
from casona_esphome.plugin import EsphomePlugin

DEVICE = "00005e005379"
INFOS = [
    SensorInfo(object_id="counter", name="Counter", key=1),
    SwitchInfo(object_id="relay", name="Relay", key=2),
    EventInfo(object_id="bell", name="Bell", key=3),
]
REACHABLE = {"host": "node", "encryption_key": "k"}
SILENT = {"host": "silent", "encryption_key": "k"}
UNREACHABLE = {"host": "off", "encryption_key": "k"}
KEY = "c2VjcmV0LWtleS1zZWNyZXQta2V5LXNlY3JldC1rZXk="
WRONG_KEY = {"host": "node", "encryption_key": KEY}


class FakeClient:
    def __init__(self, host, port, password, **kwargs):
        self.host = host
        self.key = kwargs["noise_psk"]
        self.on_state = None
        self.commands = []

    async def device_info_and_list_entities(self):
        return DeviceInfo(name="sim-node", mac_address="00:00:5E:00:53:79"), INFOS, []

    def subscribe_states(self, on_state):
        self.on_state = on_state
        if self.host == "node":
            on_state(SensorState(key=1, state=3.0))
            on_state(SwitchState(key=2, state=False))

    def switch_command(self, key, state, device_id=0):
        self.commands.append((key, state))

    async def connect(self, login, log_errors):
        if self.key == KEY:
            raise InvalidEncryptionKeyAPIError(f"bad key {KEY}", "sim-node")
        if self.host == "off":
            raise SocketAPIError(f"cannot reach {self.host} with {self.key}")

    async def device_info(self):
        return DeviceInfo(name="sim-node", friendly_name="Sim node")

    async def disconnect(self):
        pass


class FakeLogic:
    def __init__(self, client, on_connect, on_disconnect, **kwargs):
        self.client = client
        self.on_connect = on_connect
        self.on_disconnect = on_disconnect
        self.on_connect_error = kwargs["on_connect_error"]
        self.connecting = None

    async def start(self):
        if self.client.key == KEY:
            await self.on_connect_error(InvalidEncryptionKeyAPIError(f"bad key {KEY}", "sim-node"))
        elif self.client.host != "off":
            self.connecting = asyncio.create_task(self.on_connect())

    async def stop(self):
        pass


class Recorder:
    def __init__(self):
        self.messages = []

    async def __call__(self, topic, payload, **properties):
        self.messages.append((topic.rsplit("/", 1)[-1], json.loads(payload)))

    def states(self):
        return [m for t, m in self.messages if t == "state"]

    def logs(self):
        return [m for t, m in self.messages if t == "log"]


@pytest.fixture
def plugin(monkeypatch):
    monkeypatch.setattr(plugin_module, "APIClient", FakeClient)
    monkeypatch.setattr(plugin_module, "ReconnectLogic", FakeLogic)
    monkeypatch.setattr(plugin_module, "START_TIMEOUT", 0.2)
    monkeypatch.setattr(plugin_module, "STATES_TIMEOUT", 0.1)
    instance = EsphomePlugin()
    instance.recorder = Recorder()
    Hub("esphome", instance, instance.recorder)
    return instance


async def settle():
    for _ in range(5):
        await asyncio.sleep(0)


async def test_start_publishes_tagged_snapshot_then_live_states_until_stopped(plugin):
    await plugin.start("e1", REACHABLE, "s1")
    node = plugin.nodes["e1"]
    assert [t for t, _ in plugin.recorder.messages] == ["devices", "state", "state"]
    assert all(m["request"] == "s1" for _, m in plugin.recorder.messages)
    assert [(m["entity"], m["state"], m["available"]) for m in plugin.recorder.states()] == [
        ("counter", 3.0, True),
        ("relay", False, True),
    ]

    await plugin.command("e1", DEVICE, "relay", "turn_on", {}, "c1")
    node.client.on_state(SwitchState(key=2, state=True))
    node.client.on_state(Event(key=3, event_type="pressed"))
    await settle()
    assert node.client.commands == [(2, True)]
    assert plugin.recorder.messages[-2] == (
        "state",
        {"entry": "e1", "device": DEVICE, "entity": "relay", "state": True, "available": True, "request": "c1"},
    )
    assert plugin.recorder.messages[-1] == (
        "event",
        {"entry": "e1", "device": DEVICE, "entity": "bell", "name": "event", "data": {"event_type": "pressed"}},
    )

    await plugin.stop("e1")
    count = len(plugin.recorder.messages)
    node.client.on_state(SensorState(key=1, state=4.0))
    await node.logic.on_disconnect(True)
    await settle()
    assert len(plugin.recorder.messages) == count
    assert "e1" not in plugin.nodes


async def test_disconnect_publishes_unavailable_after_pending_states(plugin):
    await plugin.start("e1", REACHABLE, "s1")
    node = plugin.nodes["e1"]
    node.client.on_state(SensorState(key=1, state=5.0))
    await node.logic.on_disconnect(False)
    await settle()
    assert [(m["entity"], m["available"]) for m in plugin.recorder.states()[-3:]] == [
        ("counter", True),
        ("counter", False),
        ("relay", False),
    ]


async def test_overloaded_writer_recovers_latest_reading_and_preserves_queued_events(plugin, monkeypatch):
    monkeypatch.setattr(plugin_module, "MAX_PUBLICATIONS", 2)
    await plugin.start("e1", REACHABLE, "s1")
    node = plugin.nodes["e1"]
    for _ in range(2):
        node.client.on_state(Event(key=3, event_type="pressed"))
    node.client.on_state(SensorState(key=1, state=12.0))
    assert node.queue.qsize() == 2
    await settle()
    assert len([t for t, _ in plugin.recorder.messages if t == "event"]) == 2
    assert plugin.recorder.states()[-2]["state"] == 12.0
    await plugin.stop("e1")


async def test_disconnect_during_initial_wait_is_not_reported_ready(plugin):
    start = asyncio.create_task(plugin.start("e1", SILENT, "s1"))
    await settle()
    node = plugin.nodes["e1"]
    await node.logic.on_disconnect(False)
    await asyncio.wait_for(node.logic.connecting, 0.05)
    assert not node.ready.is_set()
    with pytest.raises(PluginError, match="Cannot reach the node"):
        await start
    assert plugin.recorder.messages == []
    assert "e1" not in plugin.nodes


async def test_stale_start_does_not_stop_newer_node(plugin):
    stale = asyncio.create_task(plugin.start("e1", UNREACHABLE, "s1"))
    await settle()
    await plugin.start("e1", REACHABLE, "s2")
    newer = plugin.nodes["e1"]
    with pytest.raises(PluginError, match="superseded"):
        await stale
    assert plugin.nodes["e1"] is newer
    assert not newer.stopped


async def test_wrong_key_is_named_at_setup_and_start_without_the_key(plugin):
    with pytest.raises(PluginError) as setup_error:
        await plugin.setup(WRONG_KEY, None, "")
    assert str(setup_error.value) == "Sign-in refused: wrong encryption key"
    assert (setup_error.value.reason, setup_error.value.code) == ("wrong_credentials", "InvalidEncryptionKeyAPIError")
    assert KEY not in json.dumps(setup_error.value.details)
    with pytest.raises(PluginError) as start_error:
        await plugin.start("e1", WRONG_KEY, "s1")
    assert str(start_error.value) == "Sign-in refused: set the node up again"
    assert start_error.value.reason == "wrong_credentials"
    with pytest.raises(PluginError) as unreachable:
        await plugin.setup(UNREACHABLE, None, "")
    assert str(unreachable.value) == "Cannot reach the node"


async def test_lost_node_is_logged_once_then_recovery(plugin):
    await plugin.start("e1", REACHABLE, "s1")
    node = plugin.nodes["e1"]
    await node.logic.on_disconnect(False)
    for _ in range(3):
        await node.logic.on_connect_error(SocketAPIError(f"cannot reach node with {KEY}"))
    await node.logic.on_connect()
    await settle()
    assert plugin.recorder.logs() == [
        {
            "level": "warning",
            "entry": "e1",
            "message": "Cannot reach the node",
            "reason": "connection_lost",
            "code": "SocketAPIError",
            "details": {"host": "node"},
        },
        {"level": "info", "entry": "e1", "message": "Connected again"},
    ]
    assert KEY not in json.dumps(plugin.recorder.messages)
    await plugin.stop("e1")
