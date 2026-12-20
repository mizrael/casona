import asyncio
import base64
import hashlib
import json

import pytest
from casona_plugin import Done, Form, Hub, PluginError, PublishError
from kasa.exceptions import AuthenticationError
from kasa.smartcam import SmartCamDevice
from kasa.transports.xortransport import XorTransport

import casona_tapo.plugin as plugin_module
from casona_tapo import tplink
from casona_tapo.plugin import TPLINK_FORM, TapoPlugin
from tests.fake_kasa import device, fixture, hub_fixture
from tests.test_plugin import Recorder

HOST = "10.0.0.5"
CONFIG = {"credentials_hash": "aGFzaA==", "connection_type": {"device_family": "SMART.TAPOPLUG"}}


def make(info, kind):
    _, transport = device(info, HOST)

    async def connect(host, config):
        assert host == HOST
        dev, _ = device(info, HOST, transport)
        await dev.update()
        return dev

    plugin = TapoPlugin(link_factory=lambda hub, entry, data: tplink.Link(hub, entry, data, connect))
    plugin.recorder = Recorder()
    Hub("tapo", plugin, plugin.recorder)
    return plugin, transport, {"kind": kind, "host": HOST, "config": CONFIG}


def sent(plugin, topic):
    return [m for t, m in plugin.recorder.messages if t == topic]


def entities(plugin):
    devices = sent(plugin, "devices")[-1]["devices"]
    return {d["key"]: [(e["key"], e["kind"], e.get("unit")) for e in d["entities"]] for d in devices}


async def test_plug_maps_power_switch_and_energy_and_commands():
    plugin, transport, data = make(fixture("P110"), "plug")
    await plugin.start("e1", data, "s1")
    assert entities(plugin) == {
        "98ba5f000000": [
            ("power", "switch", None),
            ("power_w", "sensor", "W"),
            ("energy_today", "sensor", "kWh"),
        ]
    }
    states = {m["entity"]: (m["state"], m["available"]) for m in sent(plugin, "state")}
    assert states == {"power": (False, True), "power_w": (0.0, True), "energy_today": (0.0, True)}

    await plugin.command("e1", "98ba5f000000", "power", "turn_on", {}, "c1")
    assert "set_device_info" in transport.calls
    assert sent(plugin, "state")[-1]["request"] == "c1"
    with pytest.raises(PluginError):
        await plugin.command("e1", "98ba5f000000", "power_w", "turn_on", {}, "c2")
    link = plugin.cameras["e1"]
    await plugin.stop("e1")
    with pytest.raises(PluginError, match="unavailable"):
        await link.command("98ba5f000000", "power", "turn_off", {}, "c3")


async def test_power_strip_outlets_become_devices():
    plugin, _, data = make(fixture("P300"), "plug")
    await plugin.start("e1", data, "s1")
    assert entities(plugin) == {f"scrubbed_child_device_id_{i}": [("power", "switch", None)] for i in (1, 2, 3)}
    assert all("parent" not in d for d in sent(plugin, "devices")[-1]["devices"])
    await plugin.stop("e1")


async def test_hub_children_states_events_and_membership():
    plugin, transport, data = make(hub_fixture(), "hub")
    await plugin.start("e1", data, "s1")
    devices = sent(plugin, "devices")[-1]["devices"]
    assert [e["key"] for d in devices for e in d["entities"] if e.get("risky")] == ["siren"]
    assert entities(plugin) == {
        "3c52a1000000": [("siren", "switch", None)],
        "aa01": [
            ("temperature", "sensor", "°C"),
            ("humidity", "sensor", "%"),
            ("battery_low", "binary", None),
        ],
        "aa02": [("open", "binary", None), ("battery_low", "binary", None)],
        "aa03": [("motion", "binary", None), ("battery_low", "binary", None)],
        "aa04": [("battery_low", "binary", None)],
    }
    link = plugin.cameras["e1"]
    children = transport.info["get_child_device_list"]["child_device_list"]
    await link.cycle()
    assert sent(plugin, "event") == []

    children[2]["detected"] = True
    transport.child("aa04")["get_trigger_logs"]["logs"].insert(
        0, {"id": 900, "eventId": "x", "timestamp": 1, "event": "singleClick"}
    )
    transport.child("aa02")["get_trigger_logs"]["logs"].insert(
        0, {"id": 1000, "eventId": "y", "timestamp": 1, "event": "open"}
    )
    count = len(sent(plugin, "state"))
    await link.cycle()
    events = {(m["device"], m.get("entity"), m["name"]) for m in sent(plugin, "event")}
    assert events == {("aa03", "motion", "motion_detected"), ("aa04", None, "pressed"), ("aa02", "open", "opened")}
    assert [(m["device"], m["entity"], m["state"]) for m in sent(plugin, "state")[count:]] == [("aa03", "motion", True)]

    await link.cycle()
    assert len(sent(plugin, "event")) == 3

    transport.child("aa04")["get_trigger_logs"]["logs"].insert(
        0, {"id": 901, "eventId": "z", "timestamp": 2, "event": "doubleClick"}
    )
    recorder = plugin.recorder

    async def failing(topic, payload, **properties):
        if topic.endswith("/event"):
            raise PublishError("down")
        await recorder(topic, payload, **properties)

    plugin.hub._publish = failing
    with pytest.raises(PublishError):
        await link.cycle()
    plugin.hub._publish = recorder
    await link.cycle()
    assert sent(plugin, "event")[-1]["name"] == "double_pressed"

    del children[2]
    transport.info["get_child_device_component_list"]["child_component_list"].pop(2)
    await link.cycle()
    assert "aa03" not in entities(plugin)
    await plugin.stop("e1")


async def test_low_battery_and_offline_child():
    plugin, transport, data = make(hub_fixture(), "hub")
    await plugin.start("e1", data, "s1")
    children = transport.info["get_child_device_list"]["child_device_list"]
    children[0]["at_low_battery"] = True
    children[1]["status"] = "offline"
    await plugin.cameras["e1"].cycle()
    assert [(m["device"], m["message"]) for m in sent(plugin, "log")] == [("aa01", "Battery low")]
    states = {(m["device"], m["entity"]): (m["state"], m["available"]) for m in sent(plugin, "state")}
    assert states[("aa01", "battery_low")] == (True, True)
    assert states[("aa02", "open")] == (None, False)
    await plugin.stop("e1")


@pytest.mark.parametrize("model,family", [("D230", "SMART.TAPODOORBELL"), ("C410", "SMART.IPCAMERA")])
async def test_hub_camera_children_only_expose_verified_battery_readings(plugin, model, family):
    hub, transport = device(hub_fixture({}), HOST)
    await hub.update()
    info = {
        "device_id": "aa05",
        "device_model": model,
        "device_type": family,
        "category": "camera",
        "status": "configured",
        "online": True,
    }
    hub.internal_state["getChildDeviceList"] = {"child_device_list": [info]}
    link = tplink.Link(plugin.hub, "e1", {"kind": "hub", "host": HOST, "config": CONFIG})
    link.device = hub
    calls = list(transport.calls)

    async def publish(**changes):
        info.update(changes)
        await link._publish(None)
        return {m["entity"]: (m["state"], m["available"]) for m in sent(plugin, "state") if m["device"] == "aa05"}

    await publish()
    await link.snapshot("s1")
    assert "aa05" not in entities(plugin)
    assert not any(m.get("code") == "child_model" for m in sent(plugin, "log"))
    assert await publish(battery_percent=90, low_battery=False) == {"battery": (90, True), "battery_low": (False, True)}
    assert entities(plugin)["aa05"] == [("battery", "sensor", "%"), ("battery_low", "binary", None)]
    assert sent(plugin, "devices")[-1]["devices"][-1]["model"] == model
    root, child_device = sent(plugin, "devices")[-1]["devices"]
    assert "parent" not in root and child_device["parent"] == root["key"]
    with pytest.raises(PluginError, match="Unknown entity"):
        await link.command("aa05", "power", "turn_off", {}, "c1")
    offline = {"battery": (None, False), "battery_low": (None, False)}
    assert await publish(online=False) == offline
    assert await publish(online=None) == offline
    assert await publish(online=True, battery_percent=True, low_battery="false") == offline
    info.pop("low_battery")
    assert await publish(battery_percent=101) == offline
    assert await publish(battery_percent=0) == {"battery": (0, True), "battery_low": (None, False)}
    assert await publish(low_battery=True) == {"battery": (0, True), "battery_low": (True, True)}
    assert sent(plugin, "log")[-1]["message"] == "Battery low"
    assert not sent(plugin, "event") and transport.calls == calls
    rows = hub.internal_state["getChildDeviceList"]["child_device_list"]
    rows.extend([{**info, "device_id": bad} for bad in ("", "aa05&x=1", "f" * 65)])
    await link._publish(None)
    assert list(entities(plugin)) == [root["key"], "aa05"]
    hub.internal_state["getChildDeviceList"] = {"child_device_list": []}
    await publish()
    assert "aa05" not in entities(plugin)


async def test_camera_hub_never_builds_camera_children(monkeypatch):
    created = []

    async def parent(self, info, components):
        created.append(info["category"])
        return "child"

    monkeypatch.setattr(SmartCamDevice, "_try_create_child", parent)
    hub = tplink.CameraHub(HOST)
    assert await hub._try_create_child({"category": "camera", "device_id": "aa"}, {}) is None
    assert await hub._try_create_child({"category": "subg.trigger.button", "device_id": "bb"}, {}) == "child"
    assert created == ["subg.trigger.button"]

    updates = []

    async def update(self, update_children=True):
        updates.append(type(self))

    monkeypatch.setattr(SmartCamDevice, "update", update)
    h200 = {
        "credentials_hash": "aGFzaA==",
        "connection_type": {"device_family": "SMART.TAPOHUB", "encryption_type": "AES", "https": True},
    }
    connected = await tplink.connect(HOST, h200)
    assert type(connected) is tplink.CameraHub and updates == [tplink.CameraHub]
    await connected.disconnect()


async def test_unreachable_then_refused_is_logged_once_each_without_secrets(monkeypatch):
    monkeypatch.setattr(tplink, "PLUG_POLL", 0.001)
    monkeypatch.setattr(tplink, "RETRY_MIN", 0.001)
    monkeypatch.setattr(tplink, "RETRY_MAX", 0.002)
    plugin, transport, data = make(fixture("P110"), "plug")
    await plugin.start("e1", data, "s1")
    transport.down = True
    await asyncio.sleep(0.05)
    assert all(not m["available"] for m in sent(plugin, "state")[-3:])
    transport.down = False
    await asyncio.sleep(0.05)
    transport.refuse = True
    await asyncio.sleep(0.05)
    await plugin.stop("e1")
    logs = [(m["level"], m["message"], m.get("reason")) for m in sent(plugin, "log")]
    assert logs == [
        ("warning", "Cannot reach the device", "timeout"),
        ("info", "Connected again", None),
        ("error", "Sign-in refused: set the device up again", "wrong_credentials"),
    ]
    assert "aGFzaA" not in json.dumps(plugin.recorder.messages)


@pytest.fixture
def plugin():
    instance = TapoPlugin()
    instance.recorder = Recorder()
    Hub("tapo", instance, instance.recorder)
    return instance


async def test_hub_camera_children_stream_through_the_hub(plugin):
    hub, _ = device(hub_fixture({}), HOST)
    await hub.update()
    info = {
        "device_id": "0A1B2C",
        "device_model": "D230",
        "device_type": "SMART.TAPODOORBELL",
        "category": "camera",
        "status": "configured",
        "online": True,
        "alias": "Front door",
    }
    hub.internal_state["getChildDeviceList"] = {"child_device_list": [info]}
    secret = "cloud-secret"
    credentials = base64.b64encode(json.dumps({"un": "me@example.com", "pwd": secret}).encode()).decode()
    link = tplink.Link(plugin.hub, "e1", {"kind": "hub", "host": HOST, "config": {"credentials_hash": credentials}})
    link.device = hub
    await link.snapshot("s1")
    await link._publish(None)
    doorbell = sent(plugin, "devices")[-1]["devices"][-1]
    digest = hashlib.sha256(secret.encode()).hexdigest().upper()
    assert doorbell["secrets"] == {"stream": f"tapo://admin:{digest}@{HOST}/?deviceId=0A1B2C"}
    assert (doorbell["name"], doorbell["model"]) == ("Front door", "D230")
    assert entities(plugin)["0a1b2c"] == [("camera", "camera", None)]
    assert secret not in json.dumps(sent(plugin, "devices"))
    states = {(m["device"], m["entity"]): (m["state"], m["available"]) for m in sent(plugin, "state")}
    assert states["0a1b2c", "camera"] == (None, True)
    info["online"] = False
    await link._publish(None)
    assert sent(plugin, "state")[-1] == {**sent(plugin, "state")[-1], "entity": "camera", "available": False}


def test_child_streams_need_the_hub_password_and_a_hex_id():
    credentials = base64.b64encode(json.dumps({"un": "me", "pwd": "pw"}).encode()).decode()
    assert tplink.child_stream("fd00::5", {"credentials_hash": credentials}, "AB").startswith("tapo://admin:")
    assert "@[fd00::5]/?deviceId=AB" in tplink.child_stream("fd00::5", {"credentials_hash": credentials}, "AB")
    for config, child in [
        ({"credentials_hash": "aGFzaA=="}, "AB"),
        ({"credentials_hash": "!!"}, "AB"),
        ({}, "AB"),
        ({"credentials_hash": credentials}, "AB&x=1"),
        ({"credentials_hash": credentials}, ""),
    ]:
        assert tplink.child_stream(HOST, config, child) is None


async def test_setup_signs_in_plugs_and_hubs_and_keeps_only_the_hash(plugin, monkeypatch):
    async def discover(host, *, on_discovered_raw, **kwargs):
        family = "SMART.TAPOHUB" if host == HOST else "SMART.TAPOBULB"
        result = {"device_type": family, "device_model": "H200(EU)" if host == HOST else "L530"}
        on_discovered_raw({"discovery_response": {"result": result}})

    async def sign_in(host, email, password):
        if password != "right":
            raise AuthenticationError("refused")
        return "hub", "Tapo H200", {"credentials_hash": "aGFzaA=="}

    monkeypatch.setattr(tplink.Discover, "discover_single", discover)
    monkeypatch.setattr(plugin_module.tplink, "sign_in", sign_in)
    form = await plugin.setup({"host": HOST}, None, "")
    assert isinstance(form, Form) and "password" not in json.dumps(form.context)
    assert form.schema == {**TPLINK_FORM, "x-tapo": "hub", "title": "Tapo H200"}
    with pytest.raises(PluginError) as error:
        await plugin.setup({"email": "me@example.com", "password": "wrong"}, form.context, "")
    assert str(error.value) == "TP-Link sign-in refused"
    assert error.value.reason is None and error.value.code == "AuthenticationError"
    done = await plugin.setup({"email": "me@example.com", "password": "right"}, form.context, "")
    assert done == Done(
        title="Tapo H200", data={"kind": "hub", "host": HOST, "config": {"credentials_hash": "aGFzaA=="}}
    )
    with pytest.raises(PluginError) as error:
        await plugin.setup({"host": "10.0.0.6"}, None, "")
    assert (str(error.value), error.value.reason, error.value.code) == (
        tplink.UNSUPPORTED,
        "unsupported",
        "SMART.TAPOBULB",
    )


async def test_stored_config_has_the_hash_but_no_password():
    dev, _ = device(fixture("P110"), HOST)
    await dev.update()
    config = tplink.stored(dev)
    assert config["credentials_hash"] == "aGFzaA==" and "credentials" not in config
    assert "pw" not in json.dumps(config)


async def test_start_rejects_incomplete_entries(plugin):
    with pytest.raises(PluginError, match="set it up again"):
        await plugin.start("e1", {"kind": "plug", "host": HOST, "config": {}}, "s1")


async def test_smart_dimmer_power_and_brightness_are_independent(monkeypatch):
    info = fixture("P110")
    info["get_device_info"].update(type="SMART.KASASWITCH", model="HS220", brightness=65)
    info["component_nego"]["component_list"] = [
        {"id": name, "ver_code": 1} for name in ("device", "brightness", "dimmer_calibration")
    ]
    plugin, transport, _ = make(info, "dimmer")

    async def discover(host, *, on_discovered_raw=None, **kwargs):
        if on_discovered_raw:
            result = {"device_type": "SMART.KASASWITCH", "device_model": "HS220(US)"}
            on_discovered_raw({"discovery_response": {"result": result}})
        return device(info, host, transport)[0]

    monkeypatch.setattr(tplink.Discover, "discover_single", discover)
    form = await plugin.setup({"host": HOST}, None, "")
    assert form.schema == {**TPLINK_FORM, "x-tapo": "dimmer", "title": "Kasa HS220"}
    done = await plugin.setup({"email": "test@example.com", "password": "pw"}, form.context, "")
    assert done.data["kind"] == "dimmer" and done.data["config"]["credentials_hash"]
    await plugin.start("e1", done.data, "s1")
    mac = "98ba5f000000"
    assert entities(plugin) == {mac: [("light", "dimmer", None)]}
    assert sent(plugin, "state")[-1]["state"] == {"on": False, "brightness": 65}
    with pytest.raises(PluginError, match="off"):
        await plugin.command("e1", mac, "light", "set_brightness", {"brightness": 5}, "c1")
    await plugin.command("e1", mac, "light", "turn_on", {}, "c2")
    for level in (1, 100):
        await plugin.command("e1", mac, "light", "set_brightness", {"brightness": level}, "c3")
        state = sent(plugin, "state")[-1]
        assert state["state"] == {"on": True, "brightness": level} and state["request"] == "c3"
    for level in (0, 101, True, 10.5):
        with pytest.raises(PluginError, match="Invalid brightness"):
            await plugin.command("e1", mac, "light", "set_brightness", {"brightness": level}, "c4")
    assert transport.calls.count("set_device_info") == 3
    info["get_device_info"].update(device_on=False, brightness=32)
    await plugin.cameras["e1"].cycle()
    assert sent(plugin, "state")[-1]["state"] == {"on": False, "brightness": 32}
    await plugin.stop("e1")


@pytest.fixture
def legacy_device(monkeypatch):
    info = {
        "mic_type": "IOT.SMARTPLUGSWITCH",
        "model": "HS220(US)",
        "sw_ver": "1.0.3",
        "hw_ver": "2.0",
        "dev_name": "Smart Wi-Fi Dimmer",
        "alias": "Dining lights",
        "mac": "AA:BB:CC:DD:EE:FF",
        "feature": "TIM",
        "relay_state": 1,
        "brightness": 65,
    }

    async def discover(host, *, on_discovered_raw, **kwargs):
        on_discovered_raw({"discovery_response": {"system": {"get_sysinfo": info}}})

    async def send(self, request):
        commands = json.loads(request)
        response = {module: {"err_code": -1} for module in commands}
        if "system" in commands:
            if "set_relay_state" in commands["system"]:
                info["relay_state"] = commands["system"]["set_relay_state"]["state"]
                return {"system": {"set_relay_state": {"err_code": 0}}}
            response["system"] = {"get_sysinfo": dict(info)}
        if "smartlife.iot.dimmer" in commands and "set_dimmer_transition" in commands["smartlife.iot.dimmer"]:
            info["brightness"] = commands["smartlife.iot.dimmer"]["set_dimmer_transition"]["brightness"]
            response["smartlife.iot.dimmer"] = {"set_dimmer_transition": {"err_code": 0}}
        return response

    monkeypatch.setattr(tplink.Discover, "discover_single", discover)
    monkeypatch.setattr(XorTransport, "send", send)
    return info


async def test_legacy_dimmer_reconnects_without_credentials(plugin, legacy_device):
    done = await plugin.setup({"host": HOST}, None, "")
    assert done.title == "Dining lights" and "credentials_hash" not in done.data["config"]
    await plugin.start("e1", done.data, "s1")
    await plugin.command("e1", "aabbccddeeff", "light", "set_brightness", {"brightness": 37}, "c1")
    await plugin.stop("e1")
    await plugin.start("e1", done.data, "s2")
    assert sent(plugin, "state")[-1]["state"] == {"on": True, "brightness": 37}
    await plugin.stop("e1")
    done.data["config"]["connection_type"]["encryption_type"] = "KLAP"
    with pytest.raises(PluginError, match="set it up again"):
        await plugin.start("e1", done.data, "s3")


async def test_hs103_has_only_power_and_checks_model_on_reconnect(plugin, legacy_device):
    legacy_device.pop("brightness")
    legacy_device.update(model="HS103(US)", dev_name="Smart Wi-Fi Plug Mini", alias="", relay_state=0)
    done = await plugin.setup({"host": HOST}, None, "")
    assert done.title == "Kasa HS103" and done.data["kind"] == "plug"
    assert "credentials_hash" not in done.data["config"]
    await plugin.start("e1", done.data, "s1")
    mac = "aabbccddeeff"
    assert entities(plugin) == {mac: [("power", "switch", None)]}
    assert sent(plugin, "state")[-1]["state"] is False
    with pytest.raises(PluginError, match="Invalid brightness"):
        await plugin.command("e1", mac, "power", "set_brightness", {"brightness": 60}, "dim")
    await plugin.command("e1", mac, "power", "turn_on", {}, "c1")
    assert sent(plugin, "state")[-1]["state"] is True
    await plugin.stop("e1")
    await plugin.start("e1", done.data, "s2")
    assert sent(plugin, "state")[-1]["state"] is True
    await plugin.command("e1", mac, "power", "turn_off", {}, "c2")
    assert sent(plugin, "state")[-1]["state"] is False
    await plugin.stop("e1")
    legacy_device["model"] = "HS105(US)"
    with pytest.raises(PluginError) as error:
        await plugin.start("e1", done.data, "s3")
    assert error.value.reason == "unsupported"
