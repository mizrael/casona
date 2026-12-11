import asyncio
import copy
import json
import time

import pymysa.account
import pytest
from casona_plugin import Hub, PluginError, PublishError
from pymysa import AuthenticationError, MysaDevice, TransportError
from pymysa.auth import MysaAuth, Tokens

import casona_mysa.plugin as plugin_module
from casona_mysa.plugin import MysaPlugin

PASSWORD = "correct horse"
SETPOINTS = [5 + 0.5 * i for i in range(51)]
CAPABILITIES = {
    "features": {
        "climateControl": {
            "mode": {"userControllable": True, "type": "enum", "validValues": ["off", "heat"]},
            "heat": {"setpoint": {"userControllable": True, "type": "number", "validValues": SETPOINTS}},
        }
    }
}
STATE = {
    "latestTelemetry": {"isConnected": True, "reading": {"roomTemperature": 20.5, "humidity": 41}},
    "targetHeat": {"reported": {"setpoint": 21, "lockoutMin": 5, "lockoutMax": 30}},
    "modes": {"reported": {"mode": 4}},
}


class Cloud:
    def __init__(self):
        self.homes = [{"Id": "h1", "Name": "Cottage"}]
        self.records = {
            "d1": {"Id": "d1", "Name": "Living room", "Model": "BB-V3-0", "Home": "h1"},
            "ac": {"Id": "ac", "Name": "Den", "Model": "AC-V1-0", "Home": "h1"},
            "d2": {"Id": "d2", "Name": "Office", "Model": "BB-V3-0", "Home": "h2"},
        }
        self.states = {k: copy.deepcopy(STATE) for k in self.records}
        self.refresh_token = "r1"
        self.rotate = False
        self.fail = None
        self.ignore_writes = False
        self.capabilities_fail = False
        self.requests = []


@pytest.fixture
def cloud(monkeypatch):
    cloud = Cloud()

    class FakeRest:
        def __init__(self, auth, session):
            self.auth = auth

        async def _call(self, name):
            await self.auth.id_token()
            cloud.requests.append(name)
            if cloud.fail is not None:
                raise cloud.fail

        async def get_homes(self):
            await self._call("homes")
            return {"Homes": cloud.homes}

        async def get_devices(self):
            await self._call("devices")
            return {"DevicesObj": cloud.records}

        async def get_capabilities(self, device_id):
            await self._call("capabilities")
            if cloud.capabilities_fail:
                raise TransportError("/capabilities returned 503: {}")
            return CAPABILITIES

        async def get_schedules(self):
            raise TransportError("/schedules returned 404: {}")

        async def get_state_batch(self, ids):
            await self._call("batch")
            return {i: {"data": copy.deepcopy(cloud.states[i])} for i in ids}

        async def update_state(self, device_id, payload):
            await self._call("update")
            if cloud.ignore_writes:
                return {}
            for section, fields in payload.items():
                if section != "source":
                    cloud.states[device_id][section]["reported"].update(fields)
            return {}

    def login(self, password):
        if password != PASSWORD:
            raise AuthenticationError("An error occurred (NotAuthorizedException) when calling RespondToAuthChallenge")
        return Tokens("id", "access", cloud.refresh_token, time.time() + 3600)

    async def refresh(self, refresh_token):
        if refresh_token != cloud.refresh_token:
            raise AuthenticationError("Session refresh failed: NotAuthorizedException: Invalid Refresh Token")
        if cloud.rotate:
            cloud.refresh_token = refresh_token + "+"
        return Tokens("id", "access", cloud.refresh_token, time.time() + 3600)

    monkeypatch.setattr(pymysa.account, "MysaRest", FakeRest)
    monkeypatch.setitem(MysaDevice.__init__.__kwdefaults__, "interval", 0.01)
    monkeypatch.setitem(MysaDevice.__init__.__kwdefaults__, "timeout", 0.2)
    monkeypatch.setattr(MysaAuth, "_login_blocking", login)
    monkeypatch.setattr(MysaAuth, "_refresh", refresh)
    return cloud


class Recorder:
    def __init__(self):
        self.messages = []
        self.updates = []
        self.hub = None
        self.down = False

    async def __call__(self, topic, payload, **properties):
        kind = topic.removeprefix("hub/plugins/mysa/")
        message = json.loads(payload)
        if self.down and kind == "state":
            raise PublishError("broker unavailable")
        if kind == "entry/update":
            self.updates.append(message["data"])
            await self.hub.dispatch(f"hub/plugins/mysa/reply/{message['id']}", b'{"type":"ok"}')
            return
        self.messages.append((kind, message))

    def states(self):
        return [m for k, m in self.messages if k == "state"]

    def logs(self):
        return [(m["level"], m["message"]) for k, m in self.messages if k == "log"]


@pytest.fixture
def plugin(cloud):
    instance = MysaPlugin()
    instance.recorder = Recorder()
    instance.recorder.hub = Hub("mysa", instance, instance.recorder)
    yield instance


async def entry(plugin, **extra):
    done = await plugin.setup({"email": " me@example.com ", "password": PASSWORD}, None, "")
    await plugin.start("e1", {**done.data, **extra}, "s1")
    return done


async def test_setup_stores_refresh_token_not_password(plugin):
    done = await plugin.setup({"email": "me@example.com", "password": PASSWORD}, None, "")
    assert done.title == "Cottage"
    assert done.data == {"username": "me@example.com", "refresh_token": "r1", "home": "h1"}
    assert PASSWORD not in json.dumps(done.data)


async def test_setup_rejects_wrong_password(plugin):
    with pytest.raises(PluginError) as error:
        await plugin.setup({"email": "me@example.com", "password": "nope"}, None, "")
    assert str(error.value) == "Sign-in refused: wrong email or password"


async def test_setup_asks_for_the_home_when_there_are_several(plugin, cloud):
    cloud.homes = [{"Id": "h1", "Name": "Cottage"}, {"Id": "h2", "Name": "Cottage"}]
    form = await plugin.setup({"email": "me@example.com", "password": PASSWORD}, None, "")
    assert form.schema["properties"]["home"]["enum"] == ["Cottage", "Cottage (2)"]
    assert PASSWORD not in json.dumps(form.context)
    done = await plugin.setup({"home": "Cottage (2)"}, form.context, "")
    assert done.data["home"] == "h2"
    with pytest.raises(PluginError):
        await plugin.setup({"home": "Elsewhere"}, form.context, "")


async def test_setup_fails_without_homes(plugin, cloud):
    cloud.homes = []
    with pytest.raises(PluginError, match="no homes"):
        await plugin.setup({"email": "me@example.com", "password": PASSWORD}, None, "")


async def test_start_publishes_heating_devices_of_the_home(plugin):
    await entry(plugin)
    devices = [m for k, m in plugin.recorder.messages if k == "devices"]
    assert [d["key"] for d in devices[0]["devices"]] == ["d1"]
    assert [e["key"] for e in devices[0]["devices"][0]["entities"]] == ["thermostat", "humidity"]
    states = {s["entity"]: s for s in plugin.recorder.states()}
    assert states["thermostat"]["state"] == {"current": 20.5, "mode": "heat", "unit": "°C", "heat_setpoint": 21}
    assert states["thermostat"]["request"] == "s1"
    assert states["humidity"]["state"] == 41
    assert plugin.recorder.logs() == [("info", "Skipped 1 thermostat Casona does not support")]
    await plugin.stop("e1")


async def test_start_with_revoked_token_fails(plugin):
    with pytest.raises(PluginError, match="set the account up again"):
        await plugin.start("e1", {"username": "me", "refresh_token": "old", "home": "h1"}, "s1")
    assert plugin.accounts == {}


async def test_commands(plugin, cloud):
    await entry(plugin)
    await plugin.command("e1", "d1", "thermostat", "set_setpoints", {"heat": 22.5}, "c1")
    assert cloud.states["d1"]["targetHeat"]["reported"]["setpoint"] == 22.5
    assert plugin.recorder.states()[-2]["state"]["heat_setpoint"] == 22.5
    assert plugin.recorder.states()[-2]["request"] == "c1"
    await plugin.command("e1", "d1", "thermostat", "set_mode", {"mode": "off"}, "c2")
    assert cloud.states["d1"]["modes"]["reported"]["mode"] == 0
    assert plugin.recorder.states()[-2]["state"] == {"current": 20.5, "mode": "off", "unit": "°C"}
    await plugin.stop("e1")


@pytest.mark.parametrize(
    "name,data,message",
    [
        ("set_mode", {"mode": "cool"}, "only off and heat"),
        ("set_mode", {"mode": "auto"}, "only off and heat"),
        ("set_setpoints", {"cool": 24}, "only heats"),
        ("set_setpoints", {"heat": 31}, "between"),
        ("set_setpoints", {"heat": 21.3}, "refused that value"),
        ("set_setpoints", {}, "required"),
    ],
)
async def test_rejects_what_the_device_cannot_do(plugin, cloud, name, data, message):
    await entry(plugin)
    before = len(cloud.requests)
    with pytest.raises(PluginError, match=message):
        await plugin.command("e1", "d1", "thermostat", name, data, "c1")
    assert "update" not in cloud.requests[before:]
    await plugin.stop("e1")


async def test_rotated_refresh_token_is_saved(plugin, cloud, monkeypatch):
    monkeypatch.setattr(plugin_module, "POLL_INTERVAL", 0.01)
    cloud.rotate = True
    done = await entry(plugin)
    account = plugin.accounts["e1"]
    await _until(lambda: plugin.recorder.updates)
    assert plugin.recorder.updates[0] == {**done.data, "refresh_token": "r1+"}
    assert account.data["refresh_token"] == "r1+"
    await plugin.stop("e1")


async def test_poll_failures_back_off_and_mark_unavailable(plugin, cloud, monkeypatch):
    monkeypatch.setattr(plugin_module, "POLL_INTERVAL", 0.001)
    monkeypatch.setattr(plugin_module, "MAX_BACKOFF", 0.01)
    await entry(plugin)
    plugin.recorder.messages.clear()
    cloud.fail = TransportError("/state/batch returned 429: slow down")
    await _until(lambda: any(not s["available"] for s in plugin.recorder.states()))
    assert plugin.accounts["e1"].failures >= plugin_module.FAILURES_BEFORE_UNAVAILABLE
    await asyncio.sleep(0.05)
    cloud.fail = None
    await _until(lambda: plugin.recorder.logs()[-1][0] == "info")
    assert plugin.recorder.logs() == [
        ("warning", "Mysa is rate-limiting requests; retrying later"),
        ("info", "Connected again"),
    ]
    assert plugin.recorder.states()[-1]["available"]
    await plugin.stop("e1")


async def test_revoked_session_is_logged_once_without_secrets(plugin, cloud, monkeypatch):
    monkeypatch.setattr(plugin_module, "POLL_INTERVAL", 0.001)
    monkeypatch.setattr(plugin_module, "MAX_BACKOFF", 0.01)
    await entry(plugin)
    cloud.fail = AuthenticationError("Session refresh failed: NotAuthorizedException for me@example.com")
    await _until(lambda: ("error", "Sign-in refused: set the account up again") in plugin.recorder.logs())
    await asyncio.sleep(0.05)
    await plugin.stop("e1")
    logs = plugin.recorder.logs()
    assert logs.count(("error", "Sign-in refused: set the account up again")) == 1
    text = json.dumps(logs)
    for secret in ("me@example.com", PASSWORD, "NotAuthorizedException"):
        assert secret not in text


async def test_command_not_applied_is_an_error(plugin, cloud):
    await entry(plugin)
    cloud.ignore_writes = True
    with pytest.raises(PluginError, match="did not apply"):
        await plugin.command("e1", "d1", "thermostat", "set_mode", {"mode": "off"}, "c1")
    assert all(s["state"]["mode"] == "heat" for s in plugin.recorder.states() if s["entity"] == "thermostat")
    await plugin.stop("e1")


async def test_poll_survives_a_broker_outage(plugin, cloud, monkeypatch):
    monkeypatch.setattr(plugin_module, "POLL_INTERVAL", 0.01)
    await entry(plugin)
    plugin.recorder.down = True
    cloud.states["d1"]["latestTelemetry"]["reading"]["humidity"] = 50
    await asyncio.sleep(0.1)
    plugin.recorder.down = False
    await _until(lambda: any(s["state"] == 50 for s in plugin.recorder.states()))
    assert not plugin.accounts["e1"].poller.done()
    await plugin.stop("e1")


async def test_failed_start_still_saves_a_rotated_token(plugin, cloud):
    done = await plugin.setup({"email": "me@example.com", "password": PASSWORD}, None, "")
    cloud.rotate = True
    cloud.fail = TransportError("/devices returned 503: {}")
    with pytest.raises(PluginError, match="Cannot reach Mysa"):
        await plugin.start("e1", done.data, "s1")
    await _until(lambda: plugin.recorder.updates)
    assert plugin.recorder.updates[0]["refresh_token"] == "r1+"


async def test_thermostat_without_capabilities_is_kept(plugin, cloud):
    cloud.capabilities_fail = True
    cloud.states["d1"]["modes"]["reported"]["mode"] = 0
    await entry(plugin)
    devices = [m for k, m in plugin.recorder.messages if k == "devices"]
    assert [d["key"] for d in devices[0]["devices"]] == ["d1"]
    await plugin.command("e1", "d1", "thermostat", "set_mode", {"mode": "heat"}, "c1")
    assert cloud.states["d1"]["modes"]["reported"]["mode"] == 4
    await plugin.stop("e1")


async def _until(condition, timeout=2.0):
    deadline = time.monotonic() + timeout
    while not condition():
        assert time.monotonic() < deadline
        await asyncio.sleep(0.005)
