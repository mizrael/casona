import asyncio
import json
from types import SimpleNamespace

import pytest
from casona_plugin import Done, Form, Hub, PluginError

import casona_tapo.plugin as plugin_module
from casona_tapo.plugin import CLOUD_FORM, AuthError, Info, TapoPlugin
from tests.test_events import MOTION, message

DATA = {"host": "192.168.1.40", "account": "cam", "password": "secret"}
MAC = "aabbccddeeff"


class Recorder:
    def __init__(self):
        self.messages = []

    async def __call__(self, topic, payload, **properties):
        self.messages.append((topic.rsplit("/", 1)[-1], json.loads(payload)))


class FakeTapo:
    def __init__(self):
        self.private = False


class FakeService:
    def __init__(self, queue):
        self.queue = queue

    async def PullMessages(self, params):
        return SimpleNamespace(NotificationMessage=[await self.queue.get()])


class FakeManager:
    def __init__(self, queue):
        self.service = FakeService(queue)

    def get_service(self):
        return self.service

    async def shutdown(self):
        pass


class FakeCamera:
    def __init__(self, queue):
        self.queue = queue

    async def update_xaddrs(self):
        pass

    async def create_pullpoint_manager(self, interval, lost):
        return FakeManager(self.queue)

    async def close(self):
        pass


@pytest.fixture
def fakes(monkeypatch):
    state = SimpleNamespace(accounts={("cam", "secret")}, cloud=None, rtsp=True, logins=[], queue=asyncio.Queue())

    async def probe(data, subscribe):
        if (data["account"], data["password"]) not in state.accounts:
            raise RuntimeError("401")
        return Info(mac=MAC, model="C200", manufacturer="TP-Link", people=False)

    async def check(host, username, password):
        return state.rtsp

    async def login(data):
        state.logins.append(dict(data))
        cloud = data.get("cloud_password")
        if (cloud is None and state.cloud is None) or (cloud is not None and cloud == state.cloud):
            return FakeTapo()
        raise AuthError

    async def privacy(tapo):
        return tapo.private

    async def set_privacy(tapo, on):
        tapo.private = on

    monkeypatch.setattr(plugin_module, "probe", probe)
    monkeypatch.setattr(plugin_module.rtsp, "check", check)
    monkeypatch.setattr(plugin_module, "login", login)
    monkeypatch.setattr(plugin_module, "privacy", privacy)
    monkeypatch.setattr(plugin_module, "set_privacy", set_privacy)
    monkeypatch.setattr(plugin_module, "_camera", lambda data: FakeCamera(state.queue))
    return state


@pytest.fixture
def plugin():
    instance = TapoPlugin()
    instance.recorder = Recorder()
    Hub("tapo", instance, instance.recorder)
    return instance


async def test_setup_finishes_with_the_camera_account(plugin, fakes):
    result = await plugin.setup(DATA, None, "")
    assert result == Done(title="Tapo C200", data=DATA)


async def test_setup_asks_for_the_cloud_password_only_when_the_account_login_is_refused(plugin, fakes):
    fakes.cloud = "cloudpw"
    form = await plugin.setup(DATA, None, "")
    assert isinstance(form, Form) and form.schema == CLOUD_FORM
    with pytest.raises(PluginError, match="cloud password rejected"):
        await plugin.setup({"cloud_password": "nope"}, form.context, "")
    done = await plugin.setup({"cloud_password": "cloudpw"}, form.context, "")
    assert done == Done(title="Tapo C200", data={**DATA, "cloud_password": "cloudpw"})


async def test_setup_refuses_bad_ip_account_or_stream(plugin, fakes):
    with pytest.raises(PluginError, match="IP"):
        await plugin.setup({**DATA, "host": "camera.local"}, None, "")
    with pytest.raises(PluginError, match="IP"):
        await plugin.setup({**DATA, "host": " 192.168.1.40"}, None, "")
    with pytest.raises(PluginError, match="ONVIF"):
        await plugin.setup({**DATA, "password": "bad"}, None, "")
    fakes.rtsp = False
    with pytest.raises(PluginError, match="stream"):
        await plugin.setup(DATA, None, "")


async def settle():
    for _ in range(10):
        await asyncio.sleep(0)


async def test_start_reports_stream_secret_then_privacy_commands_and_motion(plugin, fakes):
    await plugin.start("e1", DATA, "s1")
    topics = [t for t, _ in plugin.recorder.messages]
    assert topics == ["devices", "state", "state"]
    devices = plugin.recorder.messages[0][1]
    assert devices["devices"][0]["secrets"] == {"stream": "rtsp://cam:secret@192.168.1.40:554/stream1"}
    assert [(e["key"], e["kind"]) for e in devices["devices"][0]["entities"]] == [
        ("camera", "camera"),
        ("privacy", "switch"),
    ]

    await plugin.command("e1", MAC, "privacy", "turn_on", {}, "c1")
    assert plugin.recorder.messages[-1] == (
        "state",
        {"entry": "e1", "device": MAC, "entity": "privacy", "state": True, "available": True, "request": "c1"},
    )

    fakes.queue.put_nowait(message(MOTION, "IsMotion", "true"))
    await settle()
    assert plugin.recorder.messages[-1] == (
        "event",
        {"entry": "e1", "device": MAC, "entity": "camera", "name": "motion_detected", "data": {}},
    )

    with pytest.raises(PluginError):
        await plugin.command("e1", MAC, "camera", "turn_on", {}, "c2")
    await plugin.stop("e1")
    assert "e1" not in plugin.cameras
