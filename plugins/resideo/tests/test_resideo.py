import asyncio
import base64
import hashlib
import json
import logging
from urllib.parse import parse_qs, urlencode, urlparse

import httpx
import pytest
from casona_plugin import Done, Form, Hub, PluginError

from casona_resideo import mapping
from casona_resideo import plugin as plugin_module
from casona_resideo.plugin import ResideoPlugin

LOGIN = "https://login.test"
API = "https://api.test"
CALLBACK = LOGIN + "/ios/com.resideo.firstalert/callback"
MAC = "00D02D000001"
ACCOUNT_ID = base64.b64encode(f"LyricThermostatDevice:{MAC}".encode()).decode()
SMOKE_ID = base64.b64encode(b"SmokeDetectorDevice:00D02D000002").decode()


def configuration(**changes):
    config = {
        "SystemSwitchCapabilities": ["Heat", "Off", "Cool", "Auto"],
        "MinimumHeatSetpointAllowed": 40.0,
        "MaximumHeatSetpointAllowed": 90.0,
        "MinimumCoolSetpointAllowed": 50.0,
        "MaximumCoolSetpointAllowed": 99.0,
        "TemperatureUnits": "C",
    }
    config.update(changes)
    return config


def shadow(**changes):
    reported = {
        "DeviceName": "Hall",
        "SystemSwitch": "Heat",
        "Setpoint": {"SetpointStatus": "NoHold", "HeatSetpoint": 70.0, "CoolSetpoint": 77.0},
        "DisplayedIndoorTemperature": 69.0,
        "DisplayedIndoorHumidity": 41,
        "ScheduleEnabled": True,
        "Online": True,
    }
    reported.update(changes)
    return reported


def accounts(devices):
    return {
        "data": {
            "consumerUsers": [
                {"consumerAccount": {"locations": [{"id": "L1", "name": "Home", "consumerDevices": devices}]}}
            ]
        }
    }


def thermostat_entry(mac=MAC, name="Hall"):
    gid = base64.b64encode(f"LyricThermostatDevice:{mac}".encode()).decode()
    return {"name": name, "device": {"deviceId": mac, "globalDeviceType": "T10", "id": gid}}


class Cloud:
    def __init__(self):
        self.email, self.password = "me@example.com", "pw"
        self.login_code = None
        self.codes = {}
        self.refresh = "r0"
        self.access = "a0"
        self.devices = [thermostat_entry(), {"name": "Smoke", "device": {"deviceId": "X", "id": SMOKE_ID}}]
        self.shadows = {MAC: shadow()}
        self.configs = {MAC: configuration()}
        self.puts = []
        self.reads = []
        self.unauthorized_once = False
        self.accounts_status = None
        self.shadow_status = None

    def issue(self):
        n = int(self.refresh[1:]) + 1
        self.refresh, self.access = f"r{n}", f"a{n}"
        return httpx.Response(
            200, json={"access_token": self.access, "refresh_token": self.refresh, "expires_in": 3600}
        )

    def code_for(self, state, challenge):
        code = f"c{len(self.codes)}"
        self.codes[code] = challenge
        return f"{CALLBACK}?{urlencode({'code': code, 'state': state})}"

    def __call__(self, request: httpx.Request) -> httpx.Response:
        url = request.url
        if url.host == "login.test":
            return self.login(request)
        assert request.headers["ocp-apim-subscription-key"]
        if request.headers.get("authorization") != f"Bearer {self.access}" or self.unauthorized_once:
            self.unauthorized_once = False
            return httpx.Response(401)
        self.reads.append(url.path)
        if url.path == "/ris-public-api/api/v1/accounts":
            if self.accounts_status:
                return httpx.Response(self.accounts_status, text=f"{self.access} {self.refresh}")
            return httpx.Response(200, json=accounts(self.devices))
        mac = url.path.split("/")[6]
        if request.method == "PUT":
            body = json.loads(request.content)
            assert body.pop("ChannelId") == "ds-notification-service"
            self.puts.append((url.path.rsplit("/", 1)[1], body))
            return httpx.Response(202, json={"TransactionId": "t"})
        if url.path.endswith("/configuration"):
            return httpx.Response(200, json={"DeviceId": mac, "Reported": self.configs[mac]})
        if self.shadow_status:
            return httpx.Response(self.shadow_status)
        return httpx.Response(200, json={"DeviceId": mac, "Reported": self.shadows[mac]})

    def login(self, request: httpx.Request) -> httpx.Response:
        path, query = request.url.path, parse_qs(request.url.query.decode())
        if path == "/authorize":
            assert query["redirect_uri"] == [CALLBACK] and query["code_challenge_method"] == ["S256"]
            self.pending = (query["state"][0], query["code_challenge"][0])
            return httpx.Response(302, headers={"Location": "/login?state=auth0"})
        if path == "/login":
            return httpx.Response(200, headers={"Set-Cookie": "_csrf=x; Path=/"}, text="<form>")
        if path == "/usernamepassword/login":
            body = json.loads(request.content)
            assert body["_csrf"] == "x" and body["state"] == "auth0" and "_csrf=x" in request.headers["cookie"]
            if self.login_code:
                return httpx.Response(400, json={"code": self.login_code})
            if (body["username"], body["password"]) != (self.email, self.password):
                return httpx.Response(401, json={"code": "invalid_user_password"})
            return httpx.Response(200, text='<input name="wresult" value="w&amp;1"><input name="wctx" value="c">')
        if path == "/login/callback":
            assert parse_qs(request.content.decode()) == {"wa": ["wsignin1.0"], "wresult": ["w&1"], "wctx": ["c"]}
            return httpx.Response(302, headers={"Location": "/authorize/resume?state=auth0"})
        if path == "/authorize/resume":
            return httpx.Response(302, headers={"Location": self.code_for(*self.pending)})
        if path == "/oauth/token":
            body = json.loads(request.content)
            if body["grant_type"] == "authorization_code":
                challenge = self.codes.pop(body["code"], None)
                digest = base64.urlsafe_b64encode(hashlib.sha256(body["code_verifier"].encode()).digest())
                if challenge != digest.decode().rstrip("=") or body["redirect_uri"] != CALLBACK:
                    return httpx.Response(403, json={"error": "invalid_grant"})
                return self.issue()
            if body["refresh_token"] != self.refresh:
                return httpx.Response(403, json={"error": "invalid_grant"})
            return self.issue()
        return httpx.Response(404)


class FakeHub:
    def __init__(self):
        self.updates = []
        self.devices = []
        self.states = {}
        self.logs = []
        self.failures = []

    async def log(self, level, message, entry=None, **failure):
        self.logs.append((level, message, entry))
        self.failures.append(failure)

    async def update_entry(self, entry, data):
        self.updates.append(data)

    async def publish_devices(self, entry, devices, request=None):
        self.devices.append(devices)

    async def publish_state(self, entry, device, entity, state, available, request=None):
        self.states[entity] = (state, available, request)


@pytest.fixture
def world():
    cloud = Cloud()
    plugin = ResideoPlugin(login=LOGIN, api=API, transport=httpx.MockTransport(cloud))
    plugin.hub = FakeHub()
    return plugin, cloud


async def started(plugin, cloud):
    await plugin.start("e1", {"refresh_token": cloud.refresh}, "s1")
    return plugin.hub


async def until(condition):
    async with asyncio.timeout(2):
        while not condition():
            await asyncio.sleep(0.005)


async def test_email_and_password_keep_only_the_refresh_token(world):
    plugin, _ = world
    form = await plugin.setup({"method": "password"}, None, "")
    assert isinstance(form, Form) and list(form.schema["properties"]) == ["email", "password"]
    done = await plugin.setup({"email": " me@example.com ", "password": "pw"}, form.context, "")
    assert done == Done(title="Home", data={"refresh_token": "r1"})
    assert "pw" not in json.dumps(form.context)


@pytest.mark.parametrize(
    ("code", "password", "message"),
    [
        (None, "nope", plugin_module.WRONG),
        ("invalid_captcha", "pw", plugin_module.CAPTCHA),
        ("too_many_attempts", "pw", plugin_module.LOCKED),
        ("something_new", "pw", plugin_module.FLOW),
    ],
)
async def test_email_and_password_refusals_have_fixed_messages(world, code, password, message):
    plugin, cloud = world
    cloud.login_code = code
    form = await plugin.setup({"method": "password"}, None, "")
    with pytest.raises(PluginError) as error:
        await plugin.setup({"email": "me@example.com", "password": password}, form.context, "")
    assert str(error.value) == message


async def test_browser_sign_in_takes_the_pasted_address_with_its_state(world):
    plugin, cloud = world
    form = await plugin.setup({"method": "browser"}, None, "")
    url = urlparse(form.schema["x-sign-in"])
    query = parse_qs(url.query)
    assert (url.scheme, url.netloc, url.path) == ("https", "login.test", "/authorize")
    assert query["redirect_uri"] == [CALLBACK] and query["code_challenge_method"] == ["S256"]
    assert form.context["verifier"] not in form.schema["x-sign-in"]
    cloud.pending = (query["state"][0], query["code_challenge"][0])
    pasted = f"Failed to launch '{cloud.code_for(*cloud.pending)}' because"
    done = await plugin.setup({"redirect": pasted}, form.context, "")
    assert done.data == {"refresh_token": "r1"}


@pytest.mark.parametrize(
    ("pasted", "message"),
    [
        ("hello", plugin_module.PASTE),
        ("https://evil.test/ios/com.resideo.firstalert/callback?code=c0&state=S", plugin_module.PASTE),
        (f"{CALLBACK}?code=c0&state=other", plugin_module.STATE),
        (f"{CALLBACK}?code=c0&code=c1&state=S", plugin_module.PASTE),
        (f"{CALLBACK}?error=access_denied&state=S", plugin_module.DECLINED),
        (f"{CALLBACK}?code=c0&state=S" + "x" * 5000, plugin_module.PASTE),
    ],
)
async def test_browser_sign_in_refuses_other_addresses(world, pasted, message):
    plugin, cloud = world
    form = await plugin.setup({"method": "browser"}, None, "")
    context = {**form.context, "state": "S"}
    with pytest.raises(PluginError) as error:
        await plugin.setup({"redirect": pasted}, context, "")
    assert str(error.value) == message
    assert cloud.codes == {}


async def test_a_refresh_token_is_exchanged_once(world):
    plugin, _ = world
    form = await plugin.setup({"method": "token"}, None, "")
    assert (await plugin.setup({"refresh_token": " r0 "}, form.context, "")).data == {"refresh_token": "r1"}
    with pytest.raises(PluginError) as error:
        await plugin.setup({"refresh_token": "r0"}, form.context, "")
    assert str(error.value) == plugin_module.TOKEN


@pytest.mark.parametrize(("status", "devices", "message"), [(500, None, "NO_LIST"), (None, [], "NO_THERMOSTATS")])
async def test_setup_says_when_the_account_lists_no_thermostats(world, status, devices, message):
    plugin, cloud = world
    cloud.accounts_status = status
    if devices is not None:
        cloud.devices = devices
    form = await plugin.setup({"method": "token"}, None, "")
    with pytest.raises(PluginError) as error:
        await plugin.setup({"refresh_token": "r0"}, form.context, "")
    assert str(error.value) == getattr(plugin_module, message)
    assert cloud.access not in json.dumps([str(error.value), error.value.details])


async def test_start_publishes_celsius_and_persists_the_rotation(world):
    plugin, cloud = world
    hub = await started(plugin, cloud)
    assert hub.updates == [{"refresh_token": "r1"}]
    device = hub.devices[0][0]
    assert (device.key, device.name, device.model) == (MAC, "Hall", "T10")
    assert [e.key for e in device.entities] == ["thermostat", "temperature", "humidity"]
    assert device.entities[0].modes == ["off", "heat", "cool", "auto"]
    assert hub.states["thermostat"] == (
        {"current": 20.6, "mode": "heat", "unit": "°C", "heat_setpoint": 21.0},
        True,
        "s1",
    )
    assert hub.states["humidity"][0] == 41.0
    await plugin.stop("e1")


async def test_stop_waits_for_a_pending_token_save(world):
    plugin, cloud = world
    hub = await started(plugin, cloud)
    gate = asyncio.Event()
    saved = []

    async def slow_update(entry, data):
        await gate.wait()
        saved.append(data)

    hub.update_entry = slow_update
    account = plugin.accounts["e1"]
    account.saving = asyncio.create_task(account.save({"refresh_token": "r9"}))
    stopping = asyncio.create_task(plugin.stop("e1"))
    await asyncio.sleep(0.01)
    assert not stopping.done()
    gate.set()
    await stopping
    assert saved == [{"refresh_token": "r9"}]


async def test_old_entries_must_be_set_up_again(world):
    plugin, _ = world
    with pytest.raises(PluginError) as error:
        await plugin.start("e1", {"key": "k", "secret": "s", "refresh_token": "r"}, "s1")
    assert str(error.value) == plugin_module.SET_UP_AGAIN


async def test_polls_read_shadows_and_the_account_list_every_fifteenth_time(world, monkeypatch):
    plugin, cloud = world
    states = []
    intervals = []
    complete = asyncio.Event()

    async def wait(delay):
        if len(intervals) == 15:
            complete.set()
            await asyncio.Future()
        intervals.append(delay)

    async def publish(topic, payload, **options):
        if topic.endswith("/state"):
            states.append(payload)
        if topic.endswith("/entry/update"):
            await plugin.hub.dispatch(options["response_topic"], b'{"type":"ok"}')

    Hub("resideo", plugin, publish)
    monkeypatch.setattr(asyncio, "sleep", wait)
    await started(plugin, cloud)
    try:
        states.clear()
        cloud.reads.clear()
        await asyncio.wait_for(complete.wait(), 2)
        assert intervals == [120] * 15
        assert cloud.reads.count("/ris-public-api/api/v1/accounts") == 1
        assert len(cloud.reads) == 16
        assert states == []
        cloud.shadows[MAC] = shadow(DisplayedIndoorHumidity=42)
        await plugin.accounts["e1"].refresh()
        assert [json.loads(state)["entity"] for state in states] == ["humidity"]
    finally:
        await plugin.stop("e1")


async def test_an_unauthorized_call_refreshes_once_and_retries(world):
    plugin, cloud = world
    hub = await started(plugin, cloud)
    cloud.unauthorized_once = True
    await plugin.accounts["e1"].refresh()
    assert hub.updates[-1] == {"refresh_token": "r2"}
    await plugin.stop("e1")


async def test_setpoints_go_out_in_whole_fahrenheit_and_are_read_back(world, monkeypatch):
    plugin, cloud = world
    monkeypatch.setattr(plugin_module, "READBACK", 0)
    hub = await started(plugin, cloud)
    await plugin.command("e1", MAC, "thermostat", "set_setpoints", {"heat": 22.5}, "c1")
    assert cloud.puts == [("heatSetpoint", {"SetpointStatus": "TemporaryHold", "SetpointValue": 73})]
    assert hub.states["thermostat"] == (
        {"current": 20.6, "mode": "heat", "unit": "°C", "heat_setpoint": 23.0},
        True,
        "c1",
    )
    await until(lambda: hub.states["thermostat"][0]["heat_setpoint"] == 21.0)
    await plugin.command("e1", MAC, "thermostat", "set_mode", {"mode": "cool"}, "c2")
    assert cloud.puts[-1] == ("systemSwitch", {"SystemSwitchValue": "Cool"})
    await plugin.stop("e1")


def test_holds_follow_the_schedule_and_auto_writes_cool_then_heat():
    auto = shadow(SystemSwitch="Auto", ScheduleEnabled=False)
    wire = mapping.setpoint_changes(configuration(), auto, {"heat": 20, "cool": 24})
    assert mapping.setpoint_commands(auto, wire) == [
        ("coolSetpoint", {"SetpointStatus": "PermanentHold", "SetpointValue": 75}),
        ("heatSetpoint", {"SetpointStatus": "PermanentHold", "SetpointValue": 68}),
    ]
    with pytest.raises(PluginError):
        mapping.setpoint_changes(configuration(), auto, {"heat": 26})
    state = mapping.states(configuration(TemperatureUnits="F"), shadow(SystemSwitch="Auto"))
    assert state["thermostat"] == {
        "current": 69.0,
        "mode": "auto",
        "unit": "°F",
        "heat_setpoint": 70.0,
        "cool_setpoint": 77.0,
    }


@pytest.mark.parametrize(
    ("data", "config"),
    [
        ({"heat": 40}, configuration()),
        ({"heat": 21.3}, configuration()),
        ({"cool": 24}, configuration(SystemSwitchCapabilities=["Heat", "Off"])),
        ({}, configuration()),
        ({"heat": 71.5}, configuration(TemperatureUnits="F")),
    ],
)
def test_setpoints_the_device_cannot_take_are_rejected(data, config):
    with pytest.raises(PluginError):
        mapping.setpoint_changes(config, shadow(), data)


@pytest.mark.parametrize(
    ("allowed", "expected"),
    [
        (["Heat", "Off"], ["off", "heat"]),
        (["Off", "EmergencyHeat"], ["off", "heat"]),
        (["EmergencyHeat", "Heat", "Off", "Cool", "Auto"], ["off", "heat", "cool", "auto"]),
        ([], None),
        (None, None),
    ],
)
def test_the_thermostat_declares_the_allowed_modes(allowed, expected):
    config = configuration(SystemSwitchCapabilities=allowed)
    entity = mapping.to_device("k", {"name": "Hall", "model": ""}, config, shadow()).entities[0]
    assert (entity.kind, entity.modes) == ("thermostat", expected)


def test_heat_uses_emergency_heat_when_that_is_the_only_heat_mode():
    only = configuration(SystemSwitchCapabilities=["Off", "EmergencyHeat"])
    assert mapping.mode_command(only, "heat") == ("systemSwitch", {"SystemSwitchValue": "EmergencyHeat"})
    assert mapping.mode_command(configuration(), "heat")[1]["SystemSwitchValue"] == "Heat"
    with pytest.raises(PluginError):
        mapping.mode_command(only, "cool")


def test_only_thermostats_are_kept():
    found, places = mapping.thermostats(accounts([thermostat_entry(), {"device": {"deviceId": "X", "id": SMOKE_ID}}]))
    assert (found, places) == ({MAC: {"name": "Hall", "model": "T10"}}, ["Home"])
    assert mapping.thermostats({"data": None}) == ({}, [])


async def test_network_errors_never_log_secrets(world, caplog):
    plugin, cloud = world

    def down(request):
        raise httpx.ConnectError(f"cannot reach {request.url} {request.headers} {request.content}")

    hub = await started(plugin, cloud)
    account = plugin.accounts["e1"]
    account.client.http = httpx.AsyncClient(transport=httpx.MockTransport(down))
    account.tokens = None
    with caplog.at_level(logging.DEBUG), pytest.raises(PluginError) as error:
        await plugin.command("e1", MAC, "thermostat", "set_mode", {"mode": "off"}, "c1")
    form = await plugin.setup({"method": "password"}, None, "")
    plugin._transport = httpx.MockTransport(down)
    with caplog.at_level(logging.DEBUG), pytest.raises(PluginError) as setup_error:
        await plugin.setup({"email": "me@example.com", "password": "hunter2"}, form.context, "")
    text = caplog.text + str(error.value) + str(setup_error.value) + json.dumps(hub.failures)
    for secret in (cloud.refresh, cloud.access, "hunter2", "me@example.com"):
        assert secret not in text
    await plugin.stop("e1")


@pytest.mark.parametrize(
    ("status", "message", "reason"),
    [
        (403, plugin_module.SET_UP_AGAIN, "wrong_credentials"),
        (429, "Resideo is rate-limiting requests; retrying later", "rate_limited"),
        (503, "Cannot reach Resideo", "connection_lost"),
        (404, "Resideo rejected the request", "other"),
    ],
)
async def test_start_errors_are_fixed_messages(world, status, message, reason):
    plugin, cloud = world
    cloud.accounts_status = status
    with pytest.raises(PluginError) as error:
        await started(plugin, cloud)
    assert str(error.value) == message
    assert (error.value.reason, error.value.code, error.value.details) == (
        reason,
        f"http.{status}",
        {"upstream_status": status},
    )


async def test_poll_failure_is_logged_once_then_recovery(world, monkeypatch):
    plugin, cloud = world
    monkeypatch.setattr(plugin_module, "POLL", 0.001)
    hub = await started(plugin, cloud)
    cloud.shadow_status = 503
    await until(lambda: hub.logs and not hub.states["thermostat"][1])
    await asyncio.sleep(0.05)
    cloud.shadow_status = None
    await until(lambda: hub.logs[-1][0] == "info")
    await plugin.stop("e1")
    assert hub.logs == [("warning", "Cannot reach Resideo", "e1"), ("info", "Connected again", "e1")]
    assert hub.failures[0] == {"reason": "connection_lost", "code": "http.503", "details": {"upstream_status": 503}}


def test_a_celsius_step_always_moves_the_fahrenheit_setpoint():
    warm = shadow(Setpoint={"SetpointStatus": "NoHold", "HeatSetpoint": 73.0, "CoolSetpoint": 77.0})
    assert mapping.states(configuration(), warm)["thermostat"]["heat_setpoint"] == 23.0
    assert mapping.setpoint_changes(configuration(), warm, {"heat": 22.5}) == {"heat": 72}
    assert mapping.setpoint_changes(configuration(), warm, {"heat": 23.5}) == {"heat": 74}
