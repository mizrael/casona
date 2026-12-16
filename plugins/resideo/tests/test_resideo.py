import asyncio
import json
import logging
from urllib.parse import parse_qs, urlparse

import httpx
import pytest
from casona_plugin import Done, Hub, PluginError, Redirect

from casona_resideo import mapping
from casona_resideo import plugin as plugin_module
from casona_resideo.plugin import ResideoPlugin

API = "https://resideo.test"
CALLBACK = "https://hub.test/api/v1/setup/callback"


def thermostat(**changes):
    device = {
        "deviceClass": "Thermostat",
        "deviceID": "LCC-00D02D",
        "userDefinedDeviceName": "Hall",
        "deviceModel": "T6-T6Pro",
        "units": "Celsius",
        "isAlive": True,
        "indoorTemperature": 20.5,
        "indoorHumidity": 41,
        "allowedModes": ["Heat", "Off", "Cool", "Auto"],
        "minHeatSetpoint": 4.5,
        "maxHeatSetpoint": 32,
        "minCoolSetpoint": 10,
        "maxCoolSetpoint": 37,
        "changeableValues": {
            "mode": "Heat",
            "heatSetpoint": 21,
            "coolSetpoint": 25,
            "thermostatSetpointStatus": "PermanentHold",
            "heatCoolMode": "Heat",
        },
    }
    device.update(changes)
    return device


class Cloud:
    def __init__(self):
        self.device = thermostat()
        self.refresh = "r0"
        self.access = "a0"
        self.posts = []
        self.unauthorized_once = False
        self.locations_status = None

    def __call__(self, request: httpx.Request) -> httpx.Response:
        path = request.url.path
        if path == "/oauth2/token":
            assert request.headers["authorization"].startswith("Basic ")
            form = parse_qs(request.content.decode())
            if form["grant_type"] == ["authorization_code"]:
                assert form["redirect_uri"] == [CALLBACK]
                if form["code"] != ["c1"]:
                    return httpx.Response(400, json={"error": "invalid_grant", "client_id": "ck123"})
            elif form["refresh_token"] != [self.refresh]:
                return httpx.Response(401)
            n = int(self.refresh[1:]) + 1
            self.refresh, self.access = f"r{n}", f"a{n}"
            return httpx.Response(
                200, json={"access_token": self.access, "refresh_token": self.refresh, "expires_in": "1799"}
            )
        if request.headers.get("authorization") != f"Bearer {self.access}" or self.unauthorized_once:
            self.unauthorized_once = False
            return httpx.Response(401)
        assert request.url.params["apikey"] == "ck123"
        if path == "/v2/locations" and self.locations_status:
            return httpx.Response(self.locations_status, text="ck123 cs456 " + self.access)
        if path == "/v2/locations":
            return httpx.Response(200, json=[{"locationID": 7, "name": "Home", "devices": [self.device]}])
        if path == "/v2/devices/thermostats/LCC-00D02D" and request.method == "POST":
            assert request.url.params["locationId"] == "7"
            body = json.loads(request.content)
            self.posts.append(body)
            self.device = {**self.device, "changeableValues": body}
            return httpx.Response(200)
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
    plugin = ResideoPlugin(api=API, http=httpx.AsyncClient(transport=httpx.MockTransport(cloud)))
    plugin.hub = FakeHub()
    return plugin, cloud


async def started(plugin, cloud):
    await plugin.start("e1", {"key": "ck123", "secret": "cs456", "refresh_token": cloud.refresh}, "s1")
    return plugin.hub


async def test_setup_redirects_then_exchanges_the_code(world):
    plugin, _ = world
    step = await plugin.setup({"consumer_key": "ck123", "consumer_secret": "cs456"}, None, CALLBACK)
    assert isinstance(step, Redirect)
    query = parse_qs(urlparse(step.url).query)
    assert step.url.startswith(API + "/oauth2/authorize?")
    assert query == {"response_type": ["code"], "client_id": ["ck123"], "redirect_uri": [CALLBACK]}
    assert "cs456" not in step.url
    done = await plugin.setup({"code": "c1"}, step.context, CALLBACK)
    assert done == Done(title="Home", data={"key": "ck123", "secret": "cs456", "refresh_token": "r1"})


async def test_start_persists_the_rotated_refresh_token_and_publishes(world):
    plugin, cloud = world
    hub = await started(plugin, cloud)
    assert hub.updates == [{"key": "ck123", "secret": "cs456", "refresh_token": "r1"}]
    assert [e.key for e in hub.devices[0][0].entities] == ["thermostat", "temperature", "humidity"]
    assert hub.devices[0][0].entities[0].modes == ["off", "heat", "cool", "auto"]
    assert hub.states["thermostat"] == (
        {"current": 20.5, "mode": "heat", "unit": "°C", "heat_setpoint": 21.0},
        True,
        "s1",
    )
    assert hub.states["humidity"][0] == 41.0


async def test_fifty_idle_thermostats_refresh_without_republishing(world, monkeypatch):
    plugin, cloud = world
    devices = [thermostat(deviceID=f"dev{i}") for i in range(50)]
    reads = []
    states = []
    intervals = []
    complete = asyncio.Event()

    async def wait(delay):
        if len(intervals) == 15:
            complete.set()
            await asyncio.Future()
        intervals.append(delay)

    def locations(request):
        if request.url.path != "/v2/locations":
            return cloud(request)
        reads.append(request.url.path)
        return httpx.Response(200, json=[{"locationID": 7, "devices": devices}])

    async def publish(topic, payload, **options):
        if topic.endswith("/state"):
            states.append(payload)
        if topic.endswith("/entry/update"):
            await plugin.hub.dispatch(options["response_topic"], b'{"type":"ok"}')

    plugin._http = httpx.AsyncClient(transport=httpx.MockTransport(locations))
    Hub("resideo", plugin, publish)
    monkeypatch.setattr(asyncio, "sleep", wait)
    await started(plugin, cloud)
    try:
        assert len(states) == 150
        states.clear()
        reads.clear()
        await asyncio.wait_for(complete.wait(), 2)
        assert intervals == [120] * 15
        assert len(reads) == 15
        assert (len(states), sum(map(len, states))) == (0, 0)
        devices[0]["indoorHumidity"] = 42
        await plugin.accounts["e1"].refresh()
        assert [json.loads(state)["entity"] for state in states] == ["humidity"]
    finally:
        await plugin.stop("e1")


async def test_an_unauthorized_call_refreshes_once_and_retries(world):
    plugin, cloud = world
    hub = await started(plugin, cloud)
    cloud.unauthorized_once = True
    await plugin.accounts["e1"].refresh()
    assert hub.updates[-1]["refresh_token"] == "r2"
    await plugin.stop("e1")


async def test_a_rotation_survives_a_failed_start_and_stop_ends_a_pending_start(world):
    plugin, cloud = world
    data = {"key": "ck123", "secret": "cs456", "refresh_token": cloud.refresh}
    calls = []

    def flaky(request):
        calls.append(request.url.path)
        if request.url.path == "/v2/locations" and len(calls) == 2:
            return httpx.Response(503)
        return cloud(request)

    plugin._http = httpx.AsyncClient(transport=httpx.MockTransport(flaky))
    with pytest.raises(PluginError):
        await plugin.start("e1", data, "s1")
    await plugin.start("e1", data, "s2")
    assert plugin.hub.updates == [{**data, "refresh_token": "r1"}]
    assert plugin.hub.states["thermostat"][2] == "s2"
    await plugin.stop("e1")
    assert "e1" not in plugin.accounts


async def test_set_setpoints_changes_only_what_is_given(world):
    plugin, cloud = world
    hub = await started(plugin, cloud)
    await plugin.command("e1", "LCC-00D02D", "thermostat", "set_setpoints", {"heat": 22.5}, "c1")
    assert cloud.posts == [{**thermostat()["changeableValues"], "heatSetpoint": 22.5}]
    assert hub.states["thermostat"][0]["heat_setpoint"] == 22.5
    assert hub.states["thermostat"][2] == "c1"
    await plugin.command("e1", "LCC-00D02D", "thermostat", "set_mode", {"mode": "cool"}, "c2")
    assert cloud.posts[-1] == {**thermostat()["changeableValues"], "heatSetpoint": 22.5, "mode": "Cool"}
    assert hub.states["thermostat"][0] == {"current": 20.5, "mode": "cool", "unit": "°C", "cool_setpoint": 25.0}
    await plugin.stop("e1")


@pytest.mark.parametrize(
    ("data", "device"),
    [
        ({"heat": 40}, thermostat()),
        ({"heat": 21.3}, thermostat()),
        ({"cool": 24}, thermostat(allowedModes=["Heat", "Off"])),
        ({}, thermostat()),
        ({"heat": 71.5}, thermostat(units="Fahrenheit", minHeatSetpoint=40, maxHeatSetpoint=90)),
    ],
)
def test_setpoints_the_device_cannot_take_are_rejected(data, device):
    with pytest.raises(PluginError):
        mapping.setpoints_change(device, data)


def test_mode_the_device_lacks_is_rejected():
    with pytest.raises(PluginError):
        mapping.mode_change(thermostat(allowedModes=["Heat", "Off"]), "auto")


def test_no_hold_becomes_a_temporary_hold_and_auto_shows_both_setpoints():
    values = {"mode": "Auto", "heatSetpoint": 20, "coolSetpoint": 24, "thermostatSetpointStatus": "NoHold"}
    device = thermostat(changeableValues=values)
    assert mapping.setpoints_change(device, {"cool": 25})["thermostatSetpointStatus"] == "TemporaryHold"
    with pytest.raises(PluginError):
        mapping.setpoints_change(device, {"heat": 26})
    state = mapping.states(thermostat(changeableValues={**values, "mode": "EmergencyHeat"}, units="Fahrenheit"))
    assert state["thermostat"] == {"current": 20.5, "mode": "heat", "unit": "°F", "heat_setpoint": 20.0}
    assert mapping.states(device)["thermostat"]["cool_setpoint"] == 24.0


async def test_network_errors_never_log_keys_or_tokens(world, caplog):
    plugin, cloud = world

    def down(request):
        raise httpx.ConnectError(f"cannot reach {request.url} {request.headers}")

    hub = await started(plugin, cloud)
    plugin.accounts["e1"].client.http = httpx.AsyncClient(transport=httpx.MockTransport(down))
    plugin.accounts["e1"].tokens = None
    with caplog.at_level(logging.DEBUG), pytest.raises(PluginError) as error:
        await plugin.command("e1", "LCC-00D02D", "thermostat", "set_mode", {"mode": "off"}, "c1")
    text = caplog.text + str(error.value)
    for secret in ("ck123", "cs456", cloud.refresh, cloud.access):
        assert secret not in text
    assert hub.states["thermostat"][1] is True
    await plugin.stop("e1")


async def test_setup_with_a_wrong_key_or_secret_says_so(world):
    plugin, _ = world
    step = await plugin.setup({"consumer_key": "ck123", "consumer_secret": "cs456"}, None, CALLBACK)
    with pytest.raises(PluginError) as error:
        await plugin.setup({"code": "bad"}, step.context, CALLBACK)
    assert str(error.value) == "Sign-in refused: check the consumer key and secret"


@pytest.mark.parametrize(
    ("status", "message", "reason"),
    [
        (403, "Sign-in refused: set the account up again", "wrong_credentials"),
        (429, "Resideo is rate-limiting requests; retrying later", "rate_limited"),
        (503, "Cannot reach Resideo", "connection_lost"),
        (404, "Resideo rejected the request", "other"),
    ],
)
async def test_start_errors_are_fixed_messages(world, status, message, reason):
    plugin, cloud = world
    cloud.locations_status = status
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
    cloud.locations_status = 503
    await until(lambda: hub.logs and not hub.states["thermostat"][1])
    await asyncio.sleep(0.05)
    cloud.locations_status = None
    await until(lambda: hub.logs[-1][0] == "info")
    await plugin.stop("e1")
    assert hub.logs == [("warning", "Cannot reach Resideo", "e1"), ("info", "Connected again", "e1")]
    assert hub.failures[0] == {"reason": "connection_lost", "code": "http.503", "details": {"upstream_status": 503}}
    for secret in ("ck123", "cs456", cloud.refresh, cloud.access):
        assert secret not in json.dumps([hub.logs, hub.failures])


async def until(condition):
    async with asyncio.timeout(2):
        while not condition():
            await asyncio.sleep(0.005)


@pytest.mark.parametrize(
    ("allowed", "expected"),
    [
        (["Heat", "Off"], ["off", "heat"]),
        (["Off", "Cool"], ["off", "cool"]),
        (["Off", "EmergencyHeat"], ["off", "heat"]),
        (["Heat", "Off", "Cool", "Auto"], ["off", "heat", "cool", "auto"]),
        ([], None),
        (None, None),
    ],
)
def test_the_thermostat_declares_the_allowed_modes(allowed, expected):
    entity = mapping.to_device("k", thermostat(allowedModes=allowed)).entities[0]
    assert (entity.kind, entity.modes) == ("thermostat", expected)


def test_heat_uses_emergency_heat_when_that_is_the_only_heat_mode():
    device = thermostat(allowedModes=["Off", "EmergencyHeat"])
    assert mapping.mode_change(device, "heat")["mode"] == "EmergencyHeat"
    assert mapping.mode_change(thermostat(), "heat")["mode"] == "Heat"
    with pytest.raises(PluginError):
        mapping.mode_change(device, "cool")
