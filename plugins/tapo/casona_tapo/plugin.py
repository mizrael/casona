import asyncio
import datetime as dt
import ipaddress
import logging
from collections import defaultdict
from collections.abc import Callable
from contextlib import suppress
from dataclasses import dataclass
from importlib.metadata import version
from typing import Any

from aiohttp import ClientError
from casona_plugin import Device, Done, Entity, Form, Hub, Plugin, PluginError, Problem, PublishError, polls
from onvif import ONVIFCamera
from onvif.exceptions import ONVIFAuthError, ONVIFError
from onvif.util import is_auth_error
from pytapo import Tapo
from zeep.exceptions import Error as ZeepError

from casona_tapo import direct, rtsp, tplink
from casona_tapo.events import MOTION_TOPIC, PEOPLE_TOPIC, Detector, parse

log = logging.getLogger("casona_tapo")

ONVIF_PORT = 2020
SUBSCRIPTION = dt.timedelta(minutes=10)
PULL_TIMEOUT = dt.timedelta(seconds=30)
PULL_LIMIT = 32
ONVIF_TIMEOUT = 20.0
TAPO_TIMEOUT = 20.0
PRIVACY_POLL = 60.0
BATTERY_POLL = 1800.0
PASSWORD_WAIT = 60.0
RETRY_MIN = 5.0
RETRY_MAX = 60.0
CLOUD_USER = "admin"
SIGN_IN_REFUSED = "Sign-in refused: set the camera up again"
CANNOT_REACH = "Cannot reach the camera"

_EVENT = {"type": "object", "properties": {}, "additionalProperties": False}

MANIFEST = {
    "version": version("casona-tapo"),
    "setup": {
        "type": "object",
        "x-tapo": "host",
        "properties": {"host": {"type": "string", "title": "IP address", "minLength": 1, "maxLength": 64}},
        "required": ["host"],
    },
    "events": {
        name: _EVENT
        for name in ("motion_detected", "person_detected", "opened", "closed", "pressed", "double_pressed", "rotated")
    },
}

CAMERA_FORM = {
    "type": "object",
    "properties": {
        "account": {"type": "string", "title": "Camera username", "minLength": 1, "maxLength": 64},
        "password": {
            "type": "string",
            "title": "Camera password",
            "format": "password",
            "minLength": 1,
            "maxLength": 64,
        },
    },
    "required": ["account", "password"],
}

TPLINK_FORM = {
    "type": "object",
    "properties": {
        "email": {"type": "string", "title": "TP-Link email", "minLength": 3, "maxLength": 128},
        "password": {
            "type": "string",
            "title": "TP-Link password",
            "format": "password",
            "minLength": 1,
            "maxLength": 128,
        },
    },
    "required": ["email", "password"],
}

CLOUD_FORM = {
    "type": "object",
    "x-tapo": "cloud",
    "properties": {
        "cloud_password": {
            "type": "string",
            "title": "Tapo cloud password",
            "format": "password",
            "minLength": 1,
            "maxLength": 128,
        }
    },
    "required": ["cloud_password"],
}


BATTERY_FORM = {**CLOUD_FORM, "x-tapo": "battery"}


class AuthError(Exception):
    pass


@dataclass
class Info:
    mac: str
    model: str
    manufacturer: str
    people: bool


def refused(error: BaseException) -> bool:
    return any(
        isinstance(e, AuthError | ONVIFAuthError) or (isinstance(e, Exception) and is_auth_error(e))
        for e in (error, error.__cause__)
    )


def _mac(value: Any) -> str | None:
    text = "".join(c for c in str(value or "").lower() if c in "0123456789abcdef")
    return text if len(text) == 12 else None


def _topics(properties: Any) -> set[str]:
    names = set()
    for element in getattr(getattr(properties, "TopicSet", None), "_value_1", None) or []:
        if hasattr(element, "iter"):
            names.update(str(node.tag).rsplit("}", 1)[-1] for node in element.iter())
    return names


def _camera(data: dict[str, Any]) -> ONVIFCamera:
    return ONVIFCamera(data["host"], ONVIF_PORT, data["account"], data["password"], no_cache=True)


async def identifies_as_camera(host: str) -> bool:
    camera = ONVIFCamera(host, ONVIF_PORT, None, None, no_cache=True)
    try:
        async with asyncio.timeout(tplink.DISCOVERY_TIMEOUT):
            service = await camera.create_devicemgmt_service()
            clock = await service.authless_GetSystemDateAndTime()
            return getattr(clock, "DateTimeType", None) in ("Manual", "NTP")
    except (OSError, ClientError, ONVIFError, ZeepError) as error:
        log.info("setup: ONVIF identification failed (%s)", type(error).__name__)
        return False
    finally:
        await camera.close()


async def probe(data: dict[str, Any], subscribe: bool) -> Info:
    camera = _camera(data)
    try:
        async with asyncio.timeout(ONVIF_TIMEOUT):
            await camera.update_xaddrs()
            device = await camera.create_devicemgmt_service()
            info = await device.GetDeviceInformation()
            if subscribe and tplink.direct_model(getattr(info, "Model", None)) in tplink.BATTERY:
                raise PluginError(tplink.UNSUPPORTED, reason="unsupported", code="battery")
            interfaces = await device.GetNetworkInterfaces()
            events = await camera.create_events_service()
            topics = _topics(await events.GetEventProperties())
            if subscribe and MOTION_TOPIC in topics:
                manager = await camera.create_pullpoint_manager(SUBSCRIPTION, lambda: None)
                await manager.shutdown()
    finally:
        await camera.close()
    mac = next((m for i in interfaces or [] if (m := _mac(getattr(getattr(i, "Info", None), "HwAddress", None)))), None)
    if mac is None:
        raise PluginError("The camera did not report its MAC address", reason="unsupported", code="no_mac")
    if MOTION_TOPIC not in topics:
        raise PluginError("The camera has no ONVIF motion events", reason="unsupported", code="no_motion_events")
    model = str(getattr(info, "Model", "") or "Camera")[:64]
    manufacturer = str(getattr(info, "Manufacturer", "") or "TP-Link")[:64]
    return Info(mac=mac, model=model, manufacturer=manufacturer, people=PEOPLE_TOPIC in topics)


def _failure(error: BaseException, data: dict[str, Any]) -> dict[str, Any]:
    if isinstance(error, AuthError) or refused(error):
        reason = "wrong_credentials"
    elif isinstance(error, TimeoutError):
        reason = "timeout"
    else:
        reason = "connection_lost"
    return {"reason": reason, "code": type(error).__name__[:31], "details": {"host": data.get("host")}}


def _login(data: dict[str, Any]) -> Tapo:
    cloud = data.get("cloud_password")
    user, password = (CLOUD_USER, cloud) if cloud else (data["account"], data["password"])
    try:
        return Tapo(data["host"], user, password, cloud or "", printWarnInformation=False)
    except Exception as error:
        if "Invalid authentication" in str(error):
            raise AuthError from None
        raise


async def login(data: dict[str, Any]) -> Tapo:
    return await asyncio.wait_for(asyncio.to_thread(_login, data), TAPO_TIMEOUT)


async def privacy(tapo: Tapo) -> bool:
    mode = await asyncio.wait_for(asyncio.to_thread(tapo.getPrivacyMode), TAPO_TIMEOUT)
    return str(mode.get("enabled")) == "on"


async def set_privacy(tapo: Tapo, on: bool) -> None:
    await asyncio.wait_for(asyncio.to_thread(tapo.setPrivacyMode, on), TAPO_TIMEOUT)


def clean_host(data: Any) -> str:
    try:
        host = str(data["host"])
        if str(ipaddress.ip_address(host)) != host:
            raise ValueError
    except KeyError, TypeError, ValueError:
        raise PluginError("Enter the device's IP address, such as 192.168.1.20") from None
    return host


def clean_link(data: Any) -> dict[str, Any]:
    if (
        not isinstance(data, dict)
        or data.get("kind") not in ("plug", "hub", "dimmer")
        or not isinstance(data.get("config"), dict)
        or not (
            data["config"].get("credentials_hash")
            or (data["kind"] in tplink.LEGACY_MODELS.values() and tplink.legacy(data["config"]))
        )
    ):
        raise PluginError("The device setup is incomplete: set it up again", reason="unsupported", code="bad_entry")
    return {"kind": data["kind"], "host": clean_host(data), "config": data["config"]}


def clean_battery(data: Any) -> dict[str, str]:
    try:
        result = {"kind": "battery", "host": clean_host(data), "model": str(data["model"]), "hash": str(data["hash"])}
    except KeyError, TypeError:
        result = {}
    if not result or result["model"] not in tplink.BATTERY or not direct.HASH.fullmatch(result["hash"]):
        raise PluginError("The device setup is incomplete: set it up again", reason="unsupported", code="bad_entry")
    password = data.get("cloud_password")
    if isinstance(password, str) and password and direct.password_hash(password) == result["hash"]:
        result["cloud_password"] = password
    return result


def battery_percent(info: Any) -> int | None:
    basic = ((info or {}).get("device_info") or {}).get("basic_info") or {}
    level = basic.get("battery_percent")
    return level if type(level) is int and 0 <= level <= 100 else None


async def read_battery(host: str, password: str) -> int | None:
    tapo = await login({"host": host, "cloud_password": password})
    return battery_percent(tapo.basicInfo)


def clean(data: Any) -> dict[str, str]:
    try:
        result = {k: str(data[k]) for k in ("host", "account", "password")}
        if str(ipaddress.ip_address(result["host"])) != result["host"]:
            raise ValueError
    except KeyError, TypeError, ValueError:
        raise PluginError("Camera IP, account and password are required") from None
    if data.get("cloud_password"):
        result["cloud_password"] = str(data["cloud_password"])
    return result


class Camera:
    def __init__(self, hub: Hub, entry: str, data: dict[str, Any]):
        self.hub = hub
        self.entry = entry
        self.data = data
        self.info: Info | None = None
        self.tapo: Tapo | None = None
        self.tapo_lock = asyncio.Lock()
        self.publish_lock = asyncio.Lock()
        self.online = False
        self.private: bool | None = None
        self.announced = False
        self.tasks: list[asyncio.Task[None]] = []
        self.problem = Problem(hub, entry)
        self.sign_in = Problem(hub, entry)

    @property
    def device(self) -> Device:
        assert self.info is not None
        return Device(
            key=self.info.mac,
            name=f"Tapo {self.info.model}",
            model=self.info.model,
            manufacturer=self.info.manufacturer,
            secrets={"stream": rtsp.stream_url(self.data["host"], self.data["account"], self.data["password"])},
            entities=[Entity("camera", "camera", "Camera"), Entity("privacy", "switch", "Privacy")],
        )

    async def start(self) -> None:
        self.info = await probe(self.data, subscribe=False)
        self.online = True
        await self._refresh_privacy()
        self.tasks = [asyncio.create_task(self._events()), asyncio.create_task(self._poll())]

    async def stop(self) -> None:
        self.announced = False
        for task in self.tasks:
            task.cancel()
        for task in self.tasks:
            with suppress(asyncio.CancelledError, Exception):
                await task

    async def snapshot(self, request: str | None) -> None:
        async with self.publish_lock:
            device = self.device
            await self.hub.publish_devices(self.entry, [device], request)
            await self.hub.publish_state(self.entry, device.key, "camera", None, self.online, request)
            await self.hub.publish_state(
                self.entry, device.key, "privacy", self.private, self.private is not None, request
            )
        self.announced = True

    async def command(self, entity: str, name: str, request: str) -> None:
        if entity != "privacy" or name not in ("turn_on", "turn_off"):
            raise PluginError("Unknown command", reason="unsupported", code="unknown_command")
        on = name == "turn_on"
        async with self.tapo_lock:
            if self.tapo is None:
                raise PluginError("The camera is unavailable", reason="connection_lost", code="signed_out")
            try:
                await set_privacy(self.tapo, on)
            except Exception as error:  # noqa: BLE001
                log.info("entry %s: privacy command failed (%s)", self.entry, type(error).__name__)
                raise PluginError("The camera rejected the command", **_failure(error, self.data)) from None
        self.private = on
        await self._publish("privacy", on, True, request)

    async def _publish(self, entity: str, state: Any, available: bool, request: str | None = None) -> None:
        if not self.announced or self.info is None:
            return
        async with self.publish_lock:
            await self.hub.publish_state(self.entry, self.info.mac, entity, state, available, request)

    async def _refresh_privacy(self) -> None:
        async with self.tapo_lock:
            try:
                if self.tapo is None:
                    self.tapo = await login(self.data)
                self.private = await privacy(self.tapo)
            except Exception as error:  # noqa: BLE001
                log.info("entry %s: privacy unavailable (%s)", self.entry, type(error).__name__)
                self.tapo = None
                self.private = None
                if isinstance(error, AuthError):
                    await self.sign_in.report("error", SIGN_IN_REFUSED, **_failure(error, self.data))
            else:
                await self.sign_in.clear("Signed in again")

    async def _poll(self) -> None:
        async for tick in polls(PRIVACY_POLL, retry_max=4 * PRIVACY_POLL):
            await self._refresh_privacy()
            if self.private is None:
                tick.failed()
            try:
                await self._publish("privacy", self.private, self.private is not None)
            except PublishError:
                log.warning("entry %s: privacy publish failed", self.entry)

    async def _set_online(self, online: bool) -> None:
        if online != self.online:
            self.online = online
            await self._publish("camera", None, online)

    async def _events(self) -> None:
        delay = RETRY_MIN
        assert self.info is not None
        detector = Detector(self.info.people)
        while True:
            lost = asyncio.Event()
            camera = _camera(self.data)
            manager = None
            connected = False
            try:
                async with asyncio.timeout(ONVIF_TIMEOUT):
                    await camera.update_xaddrs()
                    manager = await camera.create_pullpoint_manager(SUBSCRIPTION, lost.set)
                service = manager.get_service()
                connected = True
                await self._set_online(True)
                await self.problem.clear()
                delay = RETRY_MIN
                while not lost.is_set():
                    result = await service.PullMessages({"MessageLimit": PULL_LIMIT, "Timeout": PULL_TIMEOUT})
                    for message in getattr(result, "NotificationMessage", None) or []:
                        await self._notify(detector, message)
            except asyncio.CancelledError:
                raise
            except Exception as error:  # noqa: BLE001
                log.info("entry %s: event subscription lost (%s)", self.entry, type(error).__name__)
                if not connected:
                    level, message = ("error", SIGN_IN_REFUSED) if refused(error) else ("warning", CANNOT_REACH)
                    await self.problem.report(level, message, **_failure(error, self.data))
            finally:
                if manager is not None:
                    with suppress(Exception):
                        await manager.shutdown()
                with suppress(Exception):
                    await camera.close()
            await self._set_online(False)
            await asyncio.sleep(delay)
            delay = min(delay * 2, RETRY_MAX)

    async def _notify(self, detector: Detector, message: Any) -> None:
        parsed = parse(message)
        if parsed is None:
            return
        event = detector.update(*parsed)
        if event is not None and self.announced and self.info is not None:
            await self.hub.fire(self.entry, event, {}, self.info.mac, "camera")


Factory = Callable[[Hub, str, dict[str, Any]], Camera]
LinkFactory = Callable[[Hub, str, dict[str, Any]], tplink.Link]


class BatteryCamera:
    def __init__(self, hub: Hub, entry: str, data: dict[str, str], reader=None, lookup=None):
        self.hub = hub
        self.entry = entry
        self.data = data
        self.reader = reader
        self.lookup = lookup
        self.level: int | None = None
        self.battery = False
        self.announced = False
        self.task: asyncio.Task[None] | None = None
        self.publish_lock = asyncio.Lock()

    def password(self) -> str | None:
        if password := self.data.get("cloud_password"):
            return password
        return self.lookup(self.data["hash"]) if self.lookup else None

    async def start(self) -> None:
        self.task = asyncio.create_task(self._poll())

    async def stop(self) -> None:
        self.announced = False
        if self.task is not None:
            self.task.cancel()
            with suppress(asyncio.CancelledError, Exception):
                await self.task

    async def snapshot(self, request: str | None) -> None:
        self.battery = self.password() is not None
        entities = [Entity("camera", "camera", "Camera")]
        if self.battery:
            entities.append(Entity("battery", "sensor", "Battery", "%"))
        device = Device(
            key="camera",
            name=f"Tapo {self.data['model']}",
            model=self.data["model"],
            manufacturer="TP-Link",
            secrets={"stream": direct.stream_url(self.data["host"], self.data["hash"])},
            entities=entities,
        )
        async with self.publish_lock:
            await self.hub.publish_devices(self.entry, [device], request)
            await self.hub.publish_state(self.entry, device.key, "camera", None, True, request)
            if self.battery:
                await self.hub.publish_state(
                    self.entry, device.key, "battery", self.level, self.level is not None, request
                )
            self.announced = True

    async def _poll(self) -> None:
        read_at = await self._read(None)
        async for _ in polls(PASSWORD_WAIT, retry_max=PASSWORD_WAIT):
            read_at = await self._read(read_at)

    async def _read(self, read_at: float | None) -> float | None:
        now = asyncio.get_running_loop().time()
        password = self.password()
        if password is None or (read_at is not None and now - read_at < BATTERY_POLL):
            return read_at
        try:
            level = await (self.reader or read_battery)(self.data["host"], password)
        except asyncio.CancelledError:
            raise
        except Exception as error:  # noqa: BLE001
            log.info("entry %s: battery unavailable (%s)", self.entry, type(error).__name__)
            level = None
        self.level = level
        if self.announced:
            with suppress(PublishError):
                if not self.battery:
                    await self.snapshot(None)
                else:
                    async with self.publish_lock:
                        await self.hub.publish_state(self.entry, "camera", "battery", level, level is not None)
        return now


class TapoPlugin(Plugin):
    manifest = MANIFEST

    def __init__(self, factory: Factory = Camera, link_factory: LinkFactory = tplink.Link) -> None:
        self.factory = factory
        self.link_factory = link_factory
        self.cameras: dict[str, Camera | tplink.Link | BatteryCamera] = {}
        self.locks: defaultdict[str, asyncio.Lock] = defaultdict(asyncio.Lock)

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Form | Done:
        step = context.get("step") if isinstance(context, dict) else None
        if step is None:
            host = clean_host(data)
            kind, model = await tplink.detect(host)
            if kind is None:
                if not await identifies_as_camera(host):
                    raise PluginError("Device not identified", code="unidentified", details={"host": host})
                kind = "camera"
            if kind == "legacy":
                return await self._sign_in(host, None)
            if kind == "battery":
                return Form(
                    schema={**BATTERY_FORM, "title": f"Tapo {model}"},
                    context={"step": "battery", "host": host, "model": model},
                )
            schema = CAMERA_FORM if kind == "camera" else TPLINK_FORM
            title = "Kasa" if kind == "dimmer" else "Tapo"
            return Form(
                schema={**schema, "x-tapo": kind, "title": f"{title} {model}".strip()},
                context={"step": "camera" if kind == "camera" else "tplink", "host": host},
            )
        if step == "tplink":
            return await self._sign_in(context["host"], data)
        if step == "battery":
            return await self._battery(context, data)
        if step == "cloud":
            model = str(context.get("model", "Camera"))
            data = clean({**context, "cloud_password": data.get("cloud_password")})
            if "cloud_password" not in data:
                raise PluginError("Cloud password is required", reason="wrong_credentials", code="cloud_password")
        else:
            data = clean({**data, "host": context["host"]})
            data.pop("cloud_password", None)
            model = (await self._check(data)).model
        try:
            await login(data)
        except AuthError as error:
            if "cloud_password" in data:
                raise PluginError("Tapo cloud sign-in refused", **_failure(error, data)) from None
            return Form(schema=CLOUD_FORM, context={**data, "model": model, "step": "cloud"})
        except Exception as error:  # noqa: BLE001
            log.info("setup: camera login failed (%s)", type(error).__name__)
            raise PluginError("Cannot sign in to the camera", **_failure(error, data)) from None
        return Done(title=f"Tapo {model}", data=data)

    async def _sign_in(self, host: str, data: dict[str, Any] | None) -> Done:
        email, password = str((data or {}).get("email") or ""), str((data or {}).get("password") or "")
        if data is not None and (not email or not password):
            raise PluginError("TP-Link email and password are required", reason="wrong_credentials", code="missing")
        try:
            kind, title, config = await tplink.sign_in(host, email, password)
        except PluginError:
            raise
        except Exception as error:  # noqa: BLE001
            log.info("setup: TP-Link sign-in failed (%s)", type(error).__name__)
            failure = tplink.failure(error, host)
            if failure["reason"] == "wrong_credentials":
                raise PluginError("TP-Link sign-in refused", code=failure["code"], details={"host": host}) from None
            if failure["reason"] == "unsupported":
                raise PluginError(tplink.UNSUPPORTED, **failure) from None
            raise PluginError("Cannot reach the device", **failure) from None
        return Done(title=title, data={"kind": kind, "host": host, "config": config})

    async def _battery(self, context: dict[str, Any], data: dict[str, Any]) -> Done:
        password = str((data or {}).get("cloud_password") or "")
        if not password:
            raise PluginError("Cloud password is required", reason="wrong_credentials", code="cloud_password")
        entry = clean_battery({**context, "hash": direct.password_hash(password), "cloud_password": password})
        try:
            ok = await direct.check(entry["host"], entry["hash"])
        except Exception as error:  # noqa: BLE001
            log.info("setup: direct stream check failed (%s)", type(error).__name__)
            raise PluginError("Cannot reach the camera stream", **_failure(error, entry)) from None
        if not ok:
            raise PluginError(
                "Tapo cloud sign-in refused",
                reason="wrong_credentials",
                code="stream_refused",
                details={"host": entry["host"]},
            )
        return Done(title=f"Tapo {entry['model']}", data=entry)

    async def _check(self, data: dict[str, str]) -> Info:
        try:
            info = await probe(data, subscribe=True)
        except PluginError:
            raise
        except Exception as error:  # noqa: BLE001
            log.info("setup: ONVIF check failed (%s)", type(error).__name__)
            if refused(error):
                raise PluginError("Camera sign-in refused", **_failure(error, data)) from None
            raise PluginError("Cannot reach the camera over ONVIF", **_failure(error, data)) from None
        try:
            ok = await rtsp.check(data["host"], data["account"], data["password"])
        except Exception as error:  # noqa: BLE001
            log.info("setup: RTSP check failed (%s)", type(error).__name__)
            raise PluginError("Cannot reach the camera stream", **_failure(error, data)) from None
        if not ok:
            raise PluginError(
                "Camera sign-in refused",
                reason="wrong_credentials",
                code="rtsp_refused",
                details={"host": data["host"]},
            )
        return info

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        battery = isinstance(data, dict) and data.get("kind") == "battery"
        link = not battery and isinstance(data, dict) and "kind" in data
        data = clean_battery(data) if battery else clean_link(data) if link else clean(data)
        async with self.locks[entry]:
            camera = self.cameras.get(entry)
            if camera is not None and camera.data != data:
                await self._stop(entry)
                camera = None
            if camera is None:
                if battery:
                    camera = BatteryCamera(self.hub, entry, data, lookup=self._password)
                else:
                    camera = (self.link_factory if link else self.factory)(self.hub, entry, data)
                try:
                    await camera.start()
                except PluginError:
                    raise
                except Exception as error:  # noqa: BLE001
                    log.info("entry %s: device unreachable (%s)", entry, type(error).__name__)
                    await camera.stop()
                    if link:
                        failure = tplink.failure(error, data["host"])
                        message = (
                            tplink.SIGN_IN_REFUSED if failure["reason"] == "wrong_credentials" else tplink.CANNOT_REACH
                        )
                        raise PluginError(message, **failure) from None
                    message = SIGN_IN_REFUSED if refused(error) else CANNOT_REACH
                    raise PluginError(message, **_failure(error, data)) from None
                self.cameras[entry] = camera
            await camera.snapshot(request)

    def _password(self, digest: str) -> str | None:
        for camera in self.cameras.values():
            if isinstance(camera, tplink.Link):
                password = tplink.hub_password(camera.data["config"])
            else:
                password = camera.data.get("cloud_password")
            if password and direct.password_hash(password) == digest:
                return password
        return None

    async def stop(self, entry: str) -> None:
        async with self.locks[entry]:
            await self._stop(entry)

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        camera = self.cameras.get(entry)
        if isinstance(camera, tplink.Link):
            await camera.command(device, entity, name, data, request)
            return
        if camera is None or isinstance(camera, BatteryCamera) or camera.info is None or camera.info.mac != device:
            raise PluginError("Unknown entity", reason="unsupported", code="unknown_entity")
        await camera.command(entity, name, request)

    async def _stop(self, entry: str) -> None:
        camera = self.cameras.pop(entry, None)
        if camera is not None:
            await camera.stop()
