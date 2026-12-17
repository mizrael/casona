import json

import pytest
from casona_plugin import Hub
from casona_plugin import hub as hub_module

from casona_hello.plugin import HelloPlugin

PREFIX = "hub/plugins/hello/"


@pytest.fixture
def setup():
    sent = []

    async def publish(topic, payload, **properties):
        sent.append((topic.removeprefix(PREFIX), json.loads(payload) if payload.startswith(b"{") else payload))

    plugin = HelloPlugin()
    return Hub("hello", plugin, publish), sent


async def send(hub, kind, request_id, **fields):
    expires = hub_module.now_ms() + 10_000
    await hub.dispatch(PREFIX + kind, json.dumps({"id": request_id, "expires": expires, **fields}).encode())


def replies(sent, request_id):
    return [payload for topic, payload in sent if topic == f"reply/{request_id}"]


async def test_announces_manifest_and_online(setup):
    hub, sent = setup
    await hub.announce()
    assert sent == [("manifest", HelloPlugin.manifest), ("status", b"online")]


async def test_setup_returns_entry_or_error(setup):
    hub, sent = setup
    await send(hub, "setup", "s1", data={"name": " Desk "})
    await send(hub, "setup", "s2", data={"name": " "})
    assert replies(sent, "s1") == [{"type": "done", "title": "Desk", "data": {"name": "Desk"}}]
    assert replies(sent, "s2") == [{"type": "error", "message": "Name is required"}]


async def test_start_publishes_switch_and_commands_toggle_it(setup):
    hub, sent = setup
    await send(hub, "start", "r1", entry="e1", data={"name": "Desk"})
    await send(hub, "command", "c1", entry="e1", device="switch", entity="power", name="turn_on", data={})
    await send(hub, "command", "c2", entry="e1", device="switch", entity="power", name="press", data={})
    devices = [p for t, p in sent if t == "devices"]
    states = [(p["state"], p.get("request")) for t, p in sent if t == "state"]
    events = [p for t, p in sent if t == "event"]
    assert devices == [
        {
            "entry": "e1",
            "request": "r1",
            "devices": [
                {
                    "key": "switch",
                    "name": "Hello Desk",
                    "model": "Hello World",
                    "entities": [{"key": "power", "kind": "switch", "name": "Power"}],
                }
            ],
        }
    ]
    assert states == [(False, "r1"), (True, "c1")]
    assert events == [{"entry": "e1", "device": "switch", "entity": "power", "name": "toggled", "data": {"on": True}}]
    assert replies(sent, "c1") == [{"type": "ok"}]
    assert replies(sent, "c2") == [{"type": "error", "message": "Unknown command"}]
