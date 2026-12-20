import asyncio
import base64
import json
import logging
import re
from contextlib import suppress
from dataclasses import dataclass
from typing import Any

from casona_plugin import Device as HubDevice
from casona_plugin import Entity, Hub, PluginError, Problem, PublishError, polls
from kasa import Credentials, Device, DeviceConfig, DeviceType, Discover, Module
from kasa.device_factory import get_device_class_from_family, get_protocol
from kasa.exceptions import AuthenticationError, KasaException, UnsupportedDeviceError
from kasa.smartcam import SmartCamDevice

from casona_tapo import direct

log = logging.getLogger("casona_tapo")

DISCOVERY_TIMEOUT = 3
TIMEOUT = 15.0
LOG_TIMEOUT = 5.0
PLUG_POLL = 10.0
HUB_POLL = 2.0
RETRY_MIN = 5.0
RETRY_MAX = 60.0
KINDS = {"SMART.TAPOPLUG": "plug", "SMART.TAPOHUB": "hub"}
LEGACY_MODELS = {"HS103": "plug", "HS220": "dimmer"}
BATTERY = {"C410"}
DEVICE_TYPES = {DeviceType.Plug: "plug", DeviceType.Strip: "plug", DeviceType.Hub: "hub"}
SIGN_IN_REFUSED = "Sign-in refused: set the device up again"
CANNOT_REACH = "Cannot reach the device"
UNSUPPORTED = "Casona does not support this TP-Link device"
TRIGGERS = {
    "singleClick": "pressed",
    "doubleClick": "double_pressed",
    "rotation": "rotated",
    "open": "opened",
    "close": "closed",
}
LOGGED_CATEGORIES = ("subg.trigger.button", "subg.trigger.contact-sensor")
CONFIG_KEYS = ("host", "timeout", "connection_type", "credentials_hash")


@dataclass(frozen=True)
class Spec:
    feature: str
    key: str
    kind: str
    name: str
    unit: str | None = None


SPECS = (
    Spec("state", "power", "switch", "Power"),
    Spec("alarm", "siren", "switch", "Siren"),
    Spec("current_consumption", "power_w", "sensor", "Power", "W"),
    Spec("consumption_today", "energy_today", "sensor", "Energy today", "kWh"),
    Spec("temperature", "temperature", "sensor", "Temperature"),
    Spec("humidity", "humidity", "sensor", "Humidity", "%"),
    Spec("is_open", "open", "binary", "Open"),
    Spec("motion_detected", "motion", "binary", "Motion"),
    Spec("battery_level", "battery", "sensor", "Battery", "%"),
    Spec("battery_low", "battery_low", "binary", "Battery low"),
)
UNITS = {"celsius": "°C", "fahrenheit": "°F"}
DIMMER = Spec("state", "light", "dimmer", "Light")
CAMERA = Entity("camera", "camera", "Camera")
CAMERA_CATEGORY = "camera"
CAMERA_SPECS = tuple(s for s in SPECS if s.key in ("battery", "battery_low"))
CHILD_ID = re.compile(r"[0-9A-Fa-f]{1,64}")


def key(value: str) -> str:
    return re.sub(r"[^a-z0-9_]", "", value.lower())[:64]


def cameras(device: Device) -> list[dict[str, Any]]:
    listed = device.internal_state.get("getChildDeviceList")
    children = listed.get("child_device_list") if isinstance(listed, dict) else None
    return [
        c
        for c in children or []
        if isinstance(c, dict)
        and c.get("category") == CAMERA_CATEGORY
        and isinstance(c.get("device_id"), str)
        and CHILD_ID.fullmatch(c["device_id"])
    ]


def camera_value(info: dict[str, Any], spec: Spec) -> Any:
    if spec.key == "battery":
        level = info.get("battery_percent")
        return level if type(level) is int and 0 <= level <= 100 else None
    low = info.get("low_battery")
    return low if isinstance(low, bool) else None


def hub_password(config: dict[str, Any]) -> str | None:
    try:
        decoded = json.loads(base64.b64decode(str(config.get("credentials_hash") or ""), validate=True))
    except ValueError:
        return None
    password = decoded.get("pwd") if isinstance(decoded, dict) else None
    return password if isinstance(password, str) and password else None


def child_stream(host: str, config: dict[str, Any], device_id: str) -> str | None:
    password = hub_password(config)
    if password is None or not CHILD_ID.fullmatch(device_id):
        return None
    return direct.stream_url(host, direct.password_hash(password), device_id)


def specs(device: Device) -> list[Spec]:
    if device.device_type == DeviceType.Dimmer:
        brightness = device.features.get("brightness")
        if brightness and brightness.attribute_setter and "state" in device.features:
            return [DIMMER]
        return []
    return [s for s in SPECS if s.feature in device.features]


def entity(device: Device, spec: Spec) -> Entity:
    unit = spec.unit
    if spec.feature == "temperature":
        unit = UNITS.get(str(device.features["temperature"].unit), "°C")
    return Entity(spec.key, spec.kind, spec.name, unit, risky=True if spec.key == "siren" else None)


def value(device: Device, spec: Spec) -> Any:
    raw = device.features[spec.feature].value
    if spec.kind == "dimmer":
        level = device.features["brightness"].value
        if isinstance(raw, bool) and type(level) is int and 1 <= level <= 100:
            return {"on": raw, "brightness": level}
        return None
    if spec.kind in ("switch", "binary"):
        return bool(raw) if raw is not None else None
    return raw if isinstance(raw, int | float) and not isinstance(raw, bool) else None


def online(device: Device) -> bool:
    status = device.sys_info.get("status")
    return status is None or status == "online"


def model(device: Device) -> str:
    return str(device.model)[:64]


def title(alias: Any, product: str) -> str:
    brand = "Kasa" if product.startswith("HS") else "Tapo"
    return (str(alias or "").strip() or f"{brand} {product}")[:64]


def name(device: Device) -> str:
    return title(device.alias, model(device))


def failure(error: BaseException, host: str) -> dict[str, Any]:
    if isinstance(error, AuthenticationError):
        reason = "wrong_credentials"
    elif isinstance(error, TimeoutError):
        reason = "timeout"
    elif isinstance(error, UnsupportedDeviceError):
        reason = "unsupported"
    else:
        reason = "connection_lost"
    return {"reason": reason, "code": type(error).__name__[:31], "details": {"host": host}}


def direct_model(value: Any) -> str:
    if not isinstance(value, str):
        return ""
    model = value.partition("(")[0].strip().upper().removeprefix("TAPO ")
    if model in ("D230", "D230S1"):
        raise PluginError(UNSUPPORTED, reason="unsupported", code=model)
    return model if re.fullmatch(r"[A-Z0-9-]{1,24}", model) else ""


async def detect(host: str) -> tuple[str | None, str]:
    seen: dict[str, Any] = {}

    def raw(found: Any) -> None:
        response = found.get("discovery_response") if isinstance(found, dict) else None
        if isinstance(response, dict):
            seen.update(response)

    try:
        await Discover.discover_single(
            host, discovery_timeout=DISCOVERY_TIMEOUT, on_discovered_raw=raw, on_unsupported=_ignore
        )
    except (KasaException, OSError) as error:
        log.info("setup: TP-Link discovery failed (%s)", type(error).__name__)
    system = seen.get("system")
    info = system.get("get_sysinfo") if isinstance(system, dict) else None
    result = seen.get("result")
    if isinstance(result, dict) and result:
        family = result.get("device_type")
        model = direct_model(result.get("device_model"))
    elif isinstance(info, dict):
        family = info.get("mic_type") or info.get("type")
        model = direct_model(info.get("model"))
    else:
        return None, ""
    if family == "IOT.SMARTPLUGSWITCH" and model in LEGACY_MODELS:
        return "legacy", model
    if family == "SMART.KASASWITCH" and model == "HS220":
        return "dimmer", model
    if family in ("SMART.IPCAMERA", "IOT.IPCAMERA"):
        return ("battery" if model in BATTERY else "camera"), model
    if not isinstance(family, str) or not family:
        return None, ""
    if family not in KINDS:
        raise PluginError(UNSUPPORTED, reason="unsupported", code=family[:31], details={"host": host})
    return KINDS[family], model


async def _ignore(_: Any) -> None:
    pass


def legacy(config: dict[str, Any]) -> bool:
    connection = config.get("connection_type")
    return (
        isinstance(connection, dict)
        and connection.get("device_family") == "IOT.SMARTPLUGSWITCH"
        and connection.get("encryption_type") == "XOR"
    )


def supported_kind(device: Device, config: dict[str, Any]) -> str | None:
    if device.device_type == DeviceType.Dimmer:
        return "dimmer" if device.model == "HS220" and specs(device) else None
    if legacy(config):
        if device.device_type == DeviceType.Plug and device.model == "HS103" and "state" in device.features:
            return "plug"
        return None
    return DEVICE_TYPES.get(device.device_type)


async def sign_in(host: str, email: str = "", password: str = "") -> tuple[str, str, dict[str, Any]]:
    if email:
        device = await Discover.discover_single(
            host, discovery_timeout=DISCOVERY_TIMEOUT, timeout=int(TIMEOUT), credentials=Credentials(email, password)
        )
    else:
        async with asyncio.timeout(TIMEOUT):
            device = await Device.connect(host=host)
    if device is None:
        raise UnsupportedDeviceError("unsupported")
    try:
        if email:
            async with asyncio.timeout(TIMEOUT):
                await device.update()
        config = stored(device)
        kind = supported_kind(device, config)
        if kind is None or (not email and not legacy(config)):
            raise PluginError(
                UNSUPPORTED, reason="unsupported", code=device.device_type.name[:31], details={"model": device.model}
            )
        if email and not device.credentials_hash:
            raise AuthenticationError("no credentials hash")
        return kind, name(device), config
    finally:
        with suppress(Exception):
            await device.disconnect()


def stored(device: Device) -> dict[str, Any]:
    config = device.config.to_dict_control_credentials(credentials_hash=device.credentials_hash)
    return {k: config[k] for k in CONFIG_KEYS if k in config}


class CameraHub(SmartCamDevice):
    async def _try_create_child(self, info: dict, child_components: dict) -> Any:
        if info.get("category") == CAMERA_CATEGORY:
            return None
        return await super()._try_create_child(info, child_components)


async def connect(host: str, config: dict[str, Any]) -> Device:
    device_config = DeviceConfig.from_dict({**config, "host": host})
    connection = device_config.connection_type
    family = get_device_class_from_family(connection.device_family.value, https=connection.https)
    if family is not SmartCamDevice or (protocol := get_protocol(device_config)) is None:
        return await Device.connect(config=device_config)
    device = CameraHub(host, config=device_config, protocol=protocol)
    try:
        await device.update()
    except BaseException:
        await protocol.close()
        raise
    return device


class Link:
    def __init__(self, hub: Hub, entry: str, data: dict[str, Any], connect=connect):
        self.hub = hub
        self.entry = entry
        self.data = data
        self.connect = connect
        self.device: Device | None = None
        self.lock = asyncio.Lock()
        self.publish_lock = asyncio.Lock()
        self.task: asyncio.Task[None] | None = None
        self.problem = Problem(hub, entry)
        self.announced = False
        self.layout: tuple[Any, ...] = ()
        self.states: dict[tuple[str, str], tuple[Any, bool]] = {}
        self.logs: dict[str, int] = {}
        self.low: set[str] = set()
        self.skipped: set[str] = set()
        self.known: list[HubDevice] = []
        self.stopped = False

    @property
    def host(self) -> str:
        return self.data["host"]

    @property
    def interval(self) -> float:
        return HUB_POLL if self.data["kind"] == "hub" else PLUG_POLL

    async def start(self) -> None:
        await self._update()
        await self._publish(None)
        self.task = asyncio.create_task(self._run())

    async def stop(self) -> None:
        self.stopped = True
        self.announced = False
        if self.task is not None:
            self.task.cancel()
            with suppress(asyncio.CancelledError, Exception):
                await self.task
        async with self.lock:
            await self._close()

    async def _close(self) -> None:
        device, self.device = self.device, None
        if device is not None:
            with suppress(Exception):
                await device.disconnect()

    def members(self) -> list[tuple[str, Device]]:
        assert self.device is not None
        top = self.device
        return [(key(top.mac), top)] + [(key(c.device_id), c) for c in top.children]

    def _inventory(self) -> tuple[list[HubDevice], dict[tuple[str, str], tuple[Any, bool]], list[str]]:
        devices, readings, skipped = [], {}, []
        parent = None
        for k, device in self.members():
            up = online(device)
            entities = []
            supported = specs(device)
            for spec in supported:
                state = value(device, spec) if up else None
                entities.append(entity(device, spec))
                readings[k, spec.key] = (state, up and state is not None)
            if entities:
                devices.append(
                    HubDevice(
                        key=k,
                        name=name(device),
                        model=model(device),
                        manufacturer="TP-Link",
                        entities=entities,
                        parent=parent,
                    )
                )
                if device is self.device and self.data["kind"] == "hub":
                    parent = k
            elif device is not self.device:
                skipped.append(model(device))
        for info in cameras(self.device):
            k = key(info["device_id"])
            up = info.get("online") is True
            entities = []
            stream = child_stream(self.host, self.data["config"], info["device_id"])
            if stream is not None:
                entities.append(CAMERA)
                readings[k, CAMERA.key] = (None, up)
            for spec in CAMERA_SPECS:
                state = camera_value(info, spec)
                if state is None and (k, spec.key) not in self.states:
                    continue
                entities.append(Entity(spec.key, spec.kind, spec.name, spec.unit))
                readings[k, spec.key] = (state if up else None, up and state is not None)
            if entities:
                product = str(info.get("device_model") or "Camera")[:64]
                devices.append(
                    HubDevice(
                        key=k,
                        name=title(info.get("alias"), product),
                        model=product,
                        manufacturer="TP-Link",
                        entities=entities,
                        parent=parent,
                        secrets={"stream": stream} if stream is not None else None,
                    )
                )
        return devices, readings, skipped

    async def snapshot(self, request: str | None) -> None:
        if self.task is not None and self.task.done():
            self.task = asyncio.create_task(self._run())
        async with self.publish_lock:
            await self.hub.publish_devices(self.entry, self.known, request)
            for (device, entity_key), (state, available) in self.states.items():
                await self.hub.publish_state(self.entry, device, entity_key, state, available, request)
            self.announced = True

    async def command(self, device: str, entity_key: str, name_: str, data: dict[str, Any], request: str) -> None:
        if name_ not in ("turn_on", "turn_off", "set_brightness"):
            raise PluginError("Unknown command", reason="unsupported", code="unknown_command")
        level = data.get("brightness")
        if name_ == "set_brightness" and (
            entity_key != DIMMER.key or type(level) is not int or not 1 <= level <= 100 or len(data) != 1
        ):
            raise PluginError("Invalid brightness", reason="unsupported", code="invalid_brightness")
        on = name_ == "turn_on"
        async with self.lock:
            if self.stopped or self.device is None:
                raise PluginError("The device is unavailable", reason="connection_lost", code="offline")
            target = dict(self.members()).get(device)
            if (
                target is None
                or entity_key not in ("power", "siren", DIMMER.key)
                or entity_key not in [s.key for s in specs(target)]
            ):
                raise PluginError("Unknown entity", reason="unsupported", code="unknown_entity")
            try:
                async with asyncio.timeout(TIMEOUT):
                    if name_ == "set_brightness":
                        await self._poll()
                        if not target.is_on:
                            await self._publish(None)
                            raise PluginError("The light is off", reason="unsupported", code="light_off")
                        await target.features["brightness"].set_value(level)
                    elif entity_key == "siren":
                        alarm = target.modules[Module.Alarm]
                        await (alarm.play() if on else alarm.stop())
                    else:
                        await (target.turn_on() if on else target.turn_off())
                    await self._poll()
            except PluginError:
                raise
            except Exception as error:  # noqa: BLE001
                log.info("entry %s: command failed (%s)", self.entry, type(error).__name__)
                raise PluginError("The device rejected the command", **failure(error, self.host)) from None
            await self._publish(request)
            if entity_key == DIMMER.key:
                field, expected = ("brightness", level) if name_ == "set_brightness" else ("on", on)
                state = value(target, DIMMER)
                if not state or state[field] != expected:
                    raise PluginError("The device did not confirm the command", reason="timeout", code="not_confirmed")

    async def _poll(self) -> None:
        assert self.device is not None
        await self.device.update(update_children=False)

    async def _update(self) -> None:
        async with self.lock:
            async with asyncio.timeout(TIMEOUT):
                if self.device is None:
                    self.device = await self.connect(self.host, self.data["config"])
                    kind = self.data["kind"]
                    config = self.data["config"]
                    if (legacy(config) or kind == "dimmer") and supported_kind(self.device, config) != kind:
                        await self._close()
                        raise UnsupportedDeviceError(UNSUPPORTED)
                else:
                    await self._poll()

    async def _run(self) -> None:
        async for tick in polls(self.interval, retry_max=RETRY_MAX):
            try:
                await self.cycle()
            except asyncio.CancelledError:
                raise
            except PublishError as error:
                log.info("entry %s: publish failed (%s)", self.entry, type(error).__name__)
                continue
            except Exception as error:  # noqa: BLE001
                log.info("entry %s: update failed (%s)", self.entry, type(error).__name__)
                async with self.lock:
                    await self._close()
                with suppress(Exception):
                    await self._down()
                if isinstance(error, AuthenticationError):
                    await self.problem.report("error", SIGN_IN_REFUSED, **failure(error, self.host))
                else:
                    await self.problem.report("warning", CANNOT_REACH, **failure(error, self.host))
                tick.failed(RETRY_MIN)
                continue
            await self.problem.clear()

    async def cycle(self) -> None:
        try:
            await self._update()
        except Exception:
            if self.device is None:
                raise
            async with self.lock:
                await self._close()
            await self._update()
        async with self.lock:
            await self._publish(None)
        await self._read_logs()

    async def _down(self) -> None:
        async with self.publish_lock:
            down = {k: (state, False) for k, (state, available) in self.states.items() if available}
            self.states.update(down)
            if self.announced:
                for (device, entity_key), (state, available) in down.items():
                    await self.hub.publish_state(self.entry, device, entity_key, state, available)

    async def _publish(self, request: str | None) -> None:
        devices, readings, skipped = self._inventory()
        layout = tuple((d.key, d.name, tuple((e.key, e.unit) for e in d.entities)) for d in devices)
        async with self.publish_lock:
            relayout = layout != self.layout
            before = self.states
            self.layout, self.known, self.states = layout, devices, readings
            announced = self.announced
            if announced:
                if relayout:
                    await self.hub.publish_devices(self.entry, devices, request)
                for k, reading in readings.items():
                    await self.hub.publish_state(self.entry, k[0], k[1], reading[0], reading[1], request)
        await self._skipped(skipped)
        low = {k[0] for k, (state, available) in readings.items() if k[1] == "battery_low" and available and state}
        new_low, self.low = low - self.low, low
        if not announced:
            return
        for k, (state, available) in readings.items():
            if k[1] == "motion" and available and state and before.get(k, (True, True))[0] is False:
                await self.hub.fire(self.entry, "motion_detected", {}, k[0], k[1])
        for device in new_low:
            with suppress(Exception):
                await self.hub.log("warning", "Battery low", self.entry, device=device, code="battery_low")

    async def _skipped(self, models: list[str]) -> None:
        skipped = set(models)
        if skipped and skipped != self.skipped:
            with suppress(Exception):
                await self.hub.log(
                    "warning",
                    f"Skipped {len(models)} hub devices Casona does not support ({', '.join(sorted(skipped))[:120]})",
                    self.entry,
                    reason="unsupported",
                    code="child_model",
                )
        self.skipped = skipped

    async def _read_logs(self) -> None:
        if self.device is None:
            return
        children = [c for c in self.device.children if c.sys_info.get("category") in LOGGED_CATEGORIES and online(c)]
        try:
            async with asyncio.timeout(TIMEOUT):
                for child in children:
                    await self._child_logs(child)
        except TimeoutError:
            log.info("entry %s: trigger logs timed out", self.entry)

    async def _child_logs(self, child: Device) -> None:
        device = key(child.device_id)
        try:
            async with self.lock:
                async with asyncio.timeout(LOG_TIMEOUT):
                    result = await child.protocol.query({"get_trigger_logs": {"start_id": 0}})
        except Exception as error:  # noqa: BLE001
            log.info("entry %s: trigger logs unavailable (%s)", self.entry, type(error).__name__)
            return
        logs = (result.get("get_trigger_logs") or {}).get("logs") or []
        entries = sorted(
            (e for e in logs if isinstance(e, dict) and isinstance(e.get("id"), int)), key=lambda e: e["id"]
        )
        last = self.logs.get(device)
        if last is None or not self.announced:
            self.logs[device] = max([last or 0] + [e["id"] for e in entries])
            return
        for item in entries:
            if item["id"] <= last:
                continue
            event = TRIGGERS.get(str(item.get("event")))
            if event is not None:
                entity_key = "open" if event in ("opened", "closed") else None
                await self.hub.fire(self.entry, event, {}, device, entity_key)
            self.logs[device] = last = item["id"]
