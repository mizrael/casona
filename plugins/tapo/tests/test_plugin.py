import asyncio
import base64
import json
from types import SimpleNamespace
from unittest.mock import AsyncMock

import pytest
from casona_plugin import Done, Form, Hub, PluginError
from onvif.client import AsyncTransportProtocolErrorHandler
from onvif.exceptions import ONVIFAuthError

import casona_tapo.plugin as plugin_module
from casona_tapo import direct
from casona_tapo.plugin import BATTERY_FORM, CAMERA_FORM, CLOUD_FORM, AuthError, Info, TapoPlugin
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
        item = await self.queue.get()
        if isinstance(item, Exception):
            raise item
        return SimpleNamespace(NotificationMessage=[item])


class FakeManager:
    def __init__(self, queue):
        self.service = FakeService(queue)

    def get_service(self):
        return self.service

    async def shutdown(self):
        pass


class FakeCamera:
    def __init__(self, state):
        self.state = state
        self.queue = state.queue

    async def update_xaddrs(self):
        pass

    async def create_pullpoint_manager(self, interval, lost):
        if self.state.down:
            raise OSError(f"cannot reach rtsp://cam:secret@{DATA['host']}:554/stream1")
        return FakeManager(self.queue)

    async def close(self):
        pass


@pytest.fixture
def fakes(monkeypatch):
    state = SimpleNamespace(
        accounts={("cam", "secret")}, cloud=None, rtsp=True, logins=[], queue=asyncio.Queue(), down=False
    )

    async def probe(data, subscribe):
        if state.down:
            raise OSError("no route to host")
        if (data["account"], data["password"]) not in state.accounts:
            raise ONVIFAuthError(f"Failed to authenticate to http://{data['account']}:{data['password']}@host")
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
    monkeypatch.setattr(plugin_module, "_camera", lambda data: FakeCamera(state))

    async def detect(host):
        return "camera", "C200"

    monkeypatch.setattr(plugin_module.tplink, "detect", detect)
    return state


@pytest.fixture
def plugin():
    instance = TapoPlugin()
    instance.recorder = Recorder()
    Hub("tapo", instance, instance.recorder)
    return instance


async def setup_camera(plugin, data):
    form = await plugin.setup({"host": data["host"]}, None, "")
    assert form.schema == {**CAMERA_FORM, "x-tapo": "camera", "title": "Tapo C200"}
    return await plugin.setup({"account": data["account"], "password": data["password"]}, form.context, "")


async def test_setup_finishes_with_the_camera_account(plugin, fakes):
    result = await setup_camera(plugin, DATA)
    assert result == Done(title="Tapo C200", data=DATA)


async def test_setup_asks_for_the_cloud_password_only_when_the_account_login_is_refused(plugin, fakes):
    fakes.cloud = "cloudpw"
    form = await setup_camera(plugin, DATA)
    assert isinstance(form, Form) and form.schema == CLOUD_FORM
    with pytest.raises(PluginError, match="Tapo cloud sign-in refused"):
        await plugin.setup({"cloud_password": "nope"}, form.context, "")
    done = await plugin.setup({"cloud_password": "cloudpw"}, form.context, "")
    assert done == Done(title="Tapo C200", data={**DATA, "cloud_password": "cloudpw"})


async def test_setup_refuses_bad_ip_account_or_stream(plugin, fakes):
    with pytest.raises(PluginError, match="IP"):
        await plugin.setup({"host": "camera.local"}, None, "")
    with pytest.raises(PluginError, match="IP"):
        await plugin.setup({"host": " 192.168.1.40"}, None, "")
    with pytest.raises(PluginError) as error:
        await setup_camera(plugin, {**DATA, "password": "bad"})
    assert str(error.value) == "Camera sign-in refused"
    assert error.value.reason == "wrong_credentials"
    fakes.down = True
    with pytest.raises(PluginError) as error:
        await setup_camera(plugin, DATA)
    assert str(error.value) == "Cannot reach the camera over ONVIF"
    fakes.down = False
    fakes.rtsp = False
    with pytest.raises(PluginError, match="Camera sign-in refused") as error:
        await setup_camera(plugin, DATA)
    assert error.value.code == "rtsp_refused"


async def test_ip_alone_never_selects_camera_without_onvif_evidence(plugin, monkeypatch):
    discover = AsyncMock(side_effect=TimeoutError)
    monkeypatch.setattr(plugin_module.tplink.Discover, "discover_single", discover)
    response = SimpleNamespace(status_code=200, headers={"Content-Type": "application/soap+xml"})
    response.content = (
        b'<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope" '
        b'xmlns:tds="http://www.onvif.org/ver10/device/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema">'
        b"<s:Body><tds:GetSystemDateAndTimeResponse><tds:SystemDateAndTime>"
        b"<tt:DateTimeType>Manual</tt:DateTimeType><tt:DaylightSavings>false</tt:DaylightSavings>"
        b"</tds:SystemDateAndTime></tds:GetSystemDateAndTimeResponse></s:Body></s:Envelope>"
    )
    post = AsyncMock(side_effect=[TimeoutError, SimpleNamespace(status_code=202, content=b""), response])
    monkeypatch.setattr(AsyncTransportProtocolErrorHandler, "post_xml", post)
    for _ in range(2):
        with pytest.raises(PluginError, match="Device not identified"):
            await plugin.setup({"host": DATA["host"]}, None, "")
    form = await plugin.setup({"host": DATA["host"]}, None, "")
    assert form.schema == {**CAMERA_FORM, "x-tapo": "camera", "title": "Tapo"}
    assert all("UsernameToken" not in str(node.tag) for node in post.await_args.args[1].iter())


@pytest.mark.parametrize("family", ["IOT.IPCAMERA", "SMART.IPCAMERA"])
async def test_identifies_camera_before_asking_for_credentials(plugin, monkeypatch, family):
    def discovery(model):
        if family == "IOT.IPCAMERA":
            return {"system": {"get_sysinfo": {"type": family, "model": model}}}
        return {"result": {"device_type": family, "device_model": model}}

    async def discover(host, *, on_discovered_raw, **kwargs):
        on_discovered_raw({"discovery_response": discovery(model)})

    monkeypatch.setattr(plugin_module.tplink.Discover, "discover_single", discover)
    model = "C100(US)"
    form = await plugin.setup({"host": DATA["host"]}, None, "")
    assert form.schema == {**CAMERA_FORM, "x-tapo": "camera", "title": "Tapo C100"}
    model = "C410(EU)"
    form = await plugin.setup({"host": DATA["host"]}, None, "")
    assert form.schema == {**BATTERY_FORM, "title": "Tapo C410"}
    assert form.context == {"step": "battery", "host": DATA["host"], "model": "C410"}


async def test_battery_camera_streams_directly_with_the_cloud_password_hash(plugin, monkeypatch):
    checked = []

    async def check(host, digest):
        checked.append((host, digest))
        return digest == direct.password_hash("right")

    monkeypatch.setattr(plugin_module.direct, "check", check)
    context = {"step": "battery", "host": DATA["host"], "model": "C410"}
    with pytest.raises(PluginError, match="Tapo cloud sign-in refused"):
        await plugin.setup({"cloud_password": "wrong"}, context, "")
    done = await plugin.setup({"cloud_password": "right"}, context, "")
    digest = direct.password_hash("right")
    assert done == Done(
        title="Tapo C410",
        data={"kind": "battery", "host": DATA["host"], "model": "C410", "hash": digest, "cloud_password": "right"},
    )
    assert checked[-1] == (DATA["host"], digest)
    monkeypatch.setattr(plugin_module, "read_battery", AsyncMock(return_value=64))
    await plugin.start("e1", done.data, "s1")
    await settle()
    devices = plugin.recorder.messages[0][1]
    states = {m["entity"]: (m["state"], m["available"]) for t, m in plugin.recorder.messages if t == "state"}
    assert devices["devices"][0]["secrets"] == {"stream": f"tapo://admin:{digest}@{DATA['host']}/"}
    assert "right" not in json.dumps(plugin.recorder.messages)
    assert [e["key"] for e in devices["devices"][0]["entities"]] == ["camera", "battery"]
    assert states == {"camera": (None, True), "battery": (64, True)}
    with pytest.raises(PluginError, match="Unknown entity"):
        await plugin.command("e1", "camera", "camera", "turn_on", {}, "c1")
    with pytest.raises(PluginError, match="set it up again"):
        await plugin.start("e2", {**done.data, "hash": "abc"}, "s2")
    await plugin.stop("e1")


async def test_battery_camera_reports_its_battery_level(monkeypatch):
    levels = [57, RuntimeError("asleep")]

    async def reader(host, password):
        assert (host, password) == (DATA["host"], "right")
        level = levels.pop(0)
        if isinstance(level, Exception):
            raise level
        return level

    monkeypatch.setattr(plugin_module, "BATTERY_POLL", 0)
    data = {"kind": "battery", "host": DATA["host"], "model": "C410", "hash": direct.password_hash("right")}
    assert "cloud_password" not in plugin_module.clean_battery({**data, "cloud_password": "other"})
    data = plugin_module.clean_battery({**data, "cloud_password": "right"})
    instance = TapoPlugin()
    instance.recorder = Recorder()
    Hub("tapo", instance, instance.recorder)
    camera = plugin_module.BatteryCamera(instance.hub, "e1", data, reader=reader)
    await camera.snapshot("s1")
    devices = instance.recorder.messages[0][1]
    assert [(e["key"], e.get("unit")) for e in devices["devices"][0]["entities"]] == [
        ("camera", None),
        ("battery", "%"),
    ]
    monkeypatch.setattr(plugin_module, "PASSWORD_WAIT", 0)
    await camera.start()
    for _ in range(200):
        await asyncio.sleep(0)
    await camera.stop()
    battery = [
        (m["state"], m["available"]) for t, m in instance.recorder.messages if t == "state" and m["entity"] == "battery"
    ]
    assert battery[:3] == [(None, False), (57, True), (None, False)]
    assert plugin_module.battery_percent({"device_info": {"basic_info": {"battery_percent": 101}}}) is None
    assert plugin_module.battery_percent({"device_info": {"basic_info": {"battery_percent": 80}}}) == 80


async def test_battery_camera_borrows_the_matching_password_from_the_hub(plugin, monkeypatch):
    reads = []

    async def reader(host, password):
        reads.append(password)
        return 70

    monkeypatch.setattr(plugin_module, "read_battery", reader)
    monkeypatch.setattr(plugin_module, "PASSWORD_WAIT", 0)
    monkeypatch.setattr(plugin_module, "BATTERY_POLL", 3600)
    hub_config = {"credentials_hash": base64.b64encode(json.dumps({"un": "me", "pwd": "right"}).encode()).decode()}
    hub = SimpleNamespace(data={"kind": "hub", "host": "10.0.0.9", "config": hub_config})
    other = {"kind": "battery", "host": "10.0.0.7", "model": "C410", "hash": direct.password_hash("other")}
    data = {"kind": "battery", "host": DATA["host"], "model": "C410", "hash": direct.password_hash("right")}
    await plugin.start("cam", data, "s1")
    await plugin.start("cam2", other, "s2")
    assert [e["key"] for e in sent_devices(plugin, "cam")["entities"]] == ["camera"]
    monkeypatch.setattr(plugin_module.tplink, "Link", SimpleNamespace)
    plugin.cameras["hub"] = hub
    for _ in range(50):
        await asyncio.sleep(0)
    assert reads == ["right"]
    assert [e["key"] for e in sent_devices(plugin, "cam")["entities"]] == ["camera", "battery"]
    assert "right" not in json.dumps(plugin.recorder.messages)
    plugin.cameras.pop("hub")
    await plugin.stop("cam")
    await plugin.stop("cam2")


def sent_devices(plugin, entry):
    return [m for t, m in plugin.recorder.messages if t == "devices" and m["entry"] == entry][-1]["devices"][0]


async def test_onvif_model_rejects_battery_camera_before_stream_check(plugin, monkeypatch):
    camera = AsyncMock()
    camera.create_devicemgmt_service.return_value.GetDeviceInformation.return_value = SimpleNamespace(
        Model="Tapo C410(US)"
    )
    monkeypatch.setattr(plugin_module, "_camera", lambda data: camera)
    with pytest.raises(PluginError, match="does not support"):
        await plugin.setup(DATA, {"step": "camera", "host": DATA["host"]}, "")
    camera.create_events_service.assert_not_awaited()
    camera.close.assert_awaited_once()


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


async def test_lost_camera_is_logged_once_then_recovery_without_secrets(plugin, fakes, monkeypatch):
    monkeypatch.setattr(plugin_module, "RETRY_MIN", 0.001)
    monkeypatch.setattr(plugin_module, "RETRY_MAX", 0.002)
    await plugin.start("e1", DATA, "s1")
    await settle()
    fakes.down = True
    fakes.queue.put_nowait(OSError("connection reset"))
    await asyncio.sleep(0.05)
    fakes.down = False
    await asyncio.sleep(0.05)
    await plugin.stop("e1")
    logs = [m for t, m in plugin.recorder.messages if t == "log"]
    assert logs == [
        {
            "level": "warning",
            "entry": "e1",
            "message": "Cannot reach the camera",
            "reason": "connection_lost",
            "code": "OSError",
            "details": {"host": "192.168.1.40"},
        },
        {"level": "info", "entry": "e1", "message": "Connected again"},
    ]
    assert "secret" not in json.dumps(logs)
