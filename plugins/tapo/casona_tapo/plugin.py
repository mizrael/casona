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

from casona_plugin import Device, Done, Entity, Form, Hub, Plugin, PluginError, Problem
from onvif import ONVIFCamera
from onvif.exceptions import ONVIFAuthError
from onvif.util import is_auth_error
from pytapo import Tapo

from casona_tapo import rtsp
from casona_tapo.events import MOTION_TOPIC, PEOPLE_TOPIC, Detector, parse

log = logging.getLogger("casona_tapo")

ONVIF_PORT = 2020
SUBSCRIPTION = dt.timedelta(minutes=10)
PULL_TIMEOUT = dt.timedelta(seconds=30)
PULL_LIMIT = 32
ONVIF_TIMEOUT = 20.0
TAPO_TIMEOUT = 20.0
PRIVACY_POLL = 60.0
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
        "properties": {
            "host": {"type": "string", "title": "Camera IP", "minLength": 1, "maxLength": 64},
            "account": {"type": "string", "title": "Camera account", "minLength": 1, "maxLength": 64},
            "password": {"type": "string", "title": "Password", "format": "password", "minLength": 1, "maxLength": 64},
        },
        "required": ["host", "account", "password"],
    },
    "events": {"motion_detected": _EVENT, "person_detected": _EVENT},
}

CLOUD_FORM = {
    "type": "object",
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


async def probe(data: dict[str, Any], subscribe: bool) -> Info:
    camera = _camera(data)
    try:
        async with asyncio.timeout(ONVIF_TIMEOUT):
            await camera.update_xaddrs()
            device = await camera.create_devicemgmt_service()
            info = await device.GetDeviceInformation()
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


def clean(data: Any) -> dict[str, str]:
    try:
        result = {k: str(data[k]) for k in ("host", "account", "password")}
        if str(ipaddress.ip_address(result["host"])) != result["host"]:
            raise ValueError
    except (KeyError, TypeError, ValueError):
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
        while True:
            await asyncio.sleep(PRIVACY_POLL)
            before = self.private
            await self._refresh_privacy()
            if self.private != before or self.private is None:
                await self._publish("privacy", self.private, self.private is not None)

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


class TapoPlugin(Plugin):
    manifest = MANIFEST

    def __init__(self, factory: Factory = Camera) -> None:
        self.factory = factory
        self.cameras: dict[str, Camera] = {}
        self.locks: defaultdict[str, asyncio.Lock] = defaultdict(asyncio.Lock)

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Form | Done:
        if isinstance(context, dict):
            model = str(context.get("model", "Camera"))
            data = clean({**context, "cloud_password": data.get("cloud_password")})
            if "cloud_password" not in data:
                raise PluginError("Cloud password is required", reason="wrong_credentials", code="cloud_password")
        else:
            data = clean(data)
            data.pop("cloud_password", None)
            model = (await self._check(data)).model
        try:
            await login(data)
        except AuthError as error:
            if "cloud_password" in data:
                raise PluginError("Sign-in refused: wrong Tapo cloud password", **_failure(error, data)) from None
            return Form(schema=CLOUD_FORM, context={**data, "model": model})
        except Exception as error:  # noqa: BLE001
            log.info("setup: camera login failed (%s)", type(error).__name__)
            raise PluginError("Cannot sign in to the camera", **_failure(error, data)) from None
        return Done(title=f"Tapo {model}", data=data)

    async def _check(self, data: dict[str, str]) -> Info:
        try:
            info = await probe(data, subscribe=True)
        except PluginError:
            raise
        except Exception as error:  # noqa: BLE001
            log.info("setup: ONVIF check failed (%s)", type(error).__name__)
            if refused(error):
                raise PluginError(
                    "Sign-in refused: wrong camera account or password", **_failure(error, data)
                ) from None
            raise PluginError("Cannot reach the camera over ONVIF", **_failure(error, data)) from None
        try:
            ok = await rtsp.check(data["host"], data["account"], data["password"])
        except Exception as error:  # noqa: BLE001
            log.info("setup: RTSP check failed (%s)", type(error).__name__)
            raise PluginError("Cannot reach the camera stream", **_failure(error, data)) from None
        if not ok:
            raise PluginError(
                "Sign-in refused: the stream rejected the camera account",
                reason="wrong_credentials",
                code="rtsp_refused",
                details={"host": data["host"]},
            )
        return info

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        data = clean(data)
        async with self.locks[entry]:
            camera = self.cameras.get(entry)
            if camera is not None and camera.data != data:
                await self._stop(entry)
                camera = None
            if camera is None:
                camera = self.factory(self.hub, entry, data)
                try:
                    await camera.start()
                except PluginError:
                    raise
                except Exception as error:  # noqa: BLE001
                    log.info("entry %s: camera unreachable (%s)", entry, type(error).__name__)
                    message = SIGN_IN_REFUSED if refused(error) else CANNOT_REACH
                    raise PluginError(message, **_failure(error, data)) from None
                self.cameras[entry] = camera
            await camera.snapshot(request)

    async def stop(self, entry: str) -> None:
        async with self.locks[entry]:
            await self._stop(entry)

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        camera = self.cameras.get(entry)
        if camera is None or camera.info is None or camera.info.mac != device:
            raise PluginError("Unknown entity", reason="unsupported", code="unknown_entity")
        await camera.command(entity, name, request)

    async def _stop(self, entry: str) -> None:
        camera = self.cameras.pop(entry, None)
        if camera is not None:
            await camera.stop()
