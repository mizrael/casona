import asyncio
import json
import logging
import math
import re
import time
import traceback
import unicodedata
import uuid
from collections.abc import Awaitable
from dataclasses import asdict, dataclass, field
from typing import Any, ClassVar, Protocol

log = logging.getLogger("casona_plugin")

REQUESTS = ("setup", "start", "stop", "command")
CACHE_SIZE = 1024
MAX_PUBLICATIONS = 256
MAX_QUEUED_BYTES = 4 * 1024 * 1024
MAX_STATES = 4096
MAX_HANDLERS = 64
UPDATE_DEADLINE = 600.0
LOG_LEVELS = ("info", "warning", "error")
LOG_LENGTH = 256
TITLE_LENGTH = 100
AUDIENCES = ("admin", "all")
MAX_NOTICES = 64
REASONS = (
    "normal_stop",
    "crash",
    "connection_lost",
    "wrong_credentials",
    "rate_limited",
    "unsupported",
    "timeout",
    "other",
)
SECRET_KEYS = (
    "password",
    "passwd",
    "pwd",
    "token",
    "secret",
    "key",
    "authorization",
    "cookie",
    "refresh",
    "credential",
    "rtsp",
    "session",
)


@dataclass
class Entity:
    key: str
    kind: str
    name: str
    unit: str | None = None
    modes: list[str] | None = None
    sources: list[str] | None = None
    risky: bool | None = None


@dataclass
class Device:
    key: str
    name: str
    entities: list[Entity] = field(default_factory=list)
    model: str | None = None
    manufacturer: str | None = None
    secrets: dict[str, Any] | None = None
    parent: str | None = None


@dataclass
class Form:
    schema: dict[str, Any]
    context: Any = None


@dataclass
class Redirect:
    url: str
    context: Any = None


@dataclass
class Done:
    title: str
    data: dict[str, Any]


class PluginError(Exception):
    def __init__(
        self,
        message: str,
        reason: str | None = None,
        code: str | None = None,
        details: dict[str, Any] | None = None,
    ):
        super().__init__(message)
        self.reason = reason
        self.code = code
        self.details = details


class PublishError(Exception):
    pass


class Publish(Protocol):
    def __call__(
        self,
        topic: str,
        payload: bytes,
        *,
        retain: bool = False,
        response_topic: str | None = None,
        correlation: bytes | None = None,
        expiry: int | None = None,
    ) -> Awaitable[None]: ...


class Plugin:
    manifest: ClassVar[dict[str, Any]] = {}
    hub: Hub

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Form | Redirect | Done:
        raise PluginError("Setup is not supported")

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        pass

    async def stop(self, entry: str) -> None:
        pass

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        raise PluginError("Unknown command")


def now_ms() -> int:
    return int(time.time() * 1000)


def encode(message: Any) -> bytes:
    return json.dumps(message, separators=(",", ":"), allow_nan=False).encode()


def _finite(value: Any) -> Any:
    return None if isinstance(value, float) and not math.isfinite(value) else value


def _without_none(value: dict[str, Any]) -> dict[str, Any]:
    return {k: v for k, v in value.items() if v is not None}


def safe_details(value: Any) -> Any:
    if isinstance(value, dict):
        return {
            k: safe_details(v)
            for k, v in value.items()
            if isinstance(k, str) and not any(s in k.lower() for s in SECRET_KEYS)
        }
    if isinstance(value, list):
        return [safe_details(v) for v in value]
    return _finite(value)


def _failure(reason: str | None, code: str | None, details: dict[str, Any] | None) -> dict[str, Any]:
    return _without_none(
        {
            "reason": reason if reason in REASONS else None,
            "code": code,
            "details": safe_details(details) if isinstance(details, dict) and details else None,
        }
    )


def _device(device: Device) -> dict[str, Any]:
    result = _without_none(asdict(device))
    result["entities"] = [_without_none(e) for e in result["entities"]]
    return result


def _setup_reply(result: Form | Redirect | Done) -> dict[str, Any]:
    if isinstance(result, Form):
        return {"type": "form", "schema": result.schema, "context": result.context}
    if isinstance(result, Redirect):
        return {"type": "redirect", "url": result.url, "context": result.context}
    return {"type": "done", "title": result.title, "data": result.data}


class _Publications:
    def __init__(self, start: str | None = None) -> None:
        self.lock = asyncio.Lock()
        self.sent: dict[tuple[str, str], str] = {}
        self.start = start
        self.ready = asyncio.Event()
        self.ready.set()


class Hub:
    def __init__(
        self,
        plugin_id: str,
        plugin: Plugin,
        publish: Publish,
        request_timeout: float = 10.0,
        update_deadline: float = UPDATE_DEADLINE,
    ):
        self.plugin_id = plugin_id
        self.plugin = plugin
        self.request_timeout = request_timeout
        self.update_deadline = update_deadline
        self._publish = publish
        self._prefix = f"hub/plugins/{plugin_id}/"
        self._replies: dict[str, tuple[int, asyncio.Future[dict[str, Any]]]] = {}
        self._pending: dict[str, asyncio.Future[dict[str, Any]]] = {}
        self._entries: dict[str, _Publications] = {}
        self._queued = 0
        self._queued_bytes = 0
        self._suppressed = 0
        self._handlers = 0
        self._peak = 0
        self._sent_bytes = 0
        self._notices: dict[str, bytes] = {}
        plugin.hub = self

    @property
    def subscriptions(self) -> list[str]:
        return [self._prefix + name for name in (*REQUESTS, "reply/+")]

    @property
    def status_topic(self) -> str:
        return self._prefix + "status"

    async def announce(self) -> None:
        for stream in self._entries.values():
            stream.ready.set()
        self._entries.clear()
        await self._publish(self._prefix + "manifest", encode(self.plugin.manifest), retain=True)
        await self._publish(self.status_topic, b"online", retain=True)

    async def dispatch(
        self, topic: str, payload: bytes, response_topic: str | None = None, correlation: bytes | None = None
    ) -> None:
        suffix = topic.removeprefix(self._prefix)
        if suffix.startswith("reply/"):
            self._on_reply(suffix.removeprefix("reply/"), payload)
            return
        if suffix not in REQUESTS:
            return
        try:
            request = json.loads(payload)
            request_id = str(request["id"])
            expires = int(request["expires"])
        except ValueError, KeyError, TypeError:
            log.warning("dropping malformed %s request", suffix)
            return
        if expires <= now_ms():
            log.info("dropping expired %s request %s", suffix, request_id)
            return
        started = time.monotonic()
        reply = await self._reply(suffix, request, request_id, expires)
        if suffix == "command":
            log.debug("plugin=%s command_ms=%.1f", self.plugin_id, (time.monotonic() - started) * 1000)
        sent = False
        try:
            await self._publish(
                response_topic or f"{self._prefix}reply/{request_id}",
                encode(reply),
                correlation=correlation if correlation is not None else request_id.encode(),
            )
            sent = True
        except PublishError as error:
            log.warning("reply to %s request %s not sent: %s", suffix, request_id, error)
        finally:
            if suffix == "start" and isinstance(entry := request.get("entry"), str):
                stream = self._entries.get(entry)
                if stream and stream.start == request_id:
                    if not sent or reply["type"] != "ok":
                        del self._entries[entry]
                    stream.start = None
                    stream.ready.set()

    def _reset(self, entry: str) -> None:
        if old := self._entries.pop(entry, None):
            old.ready.set()

    async def publish_devices(self, entry: str, devices: list[Device], request: str | None = None) -> None:
        message = {"entry": entry, "devices": [_device(d) for d in devices], "request": request}
        await self._send(entry, "devices", encode(_without_none(message)), request=request)

    async def publish_state(
        self, entry: str, device: str, entity: str, state: Any, available: bool, request: str | None = None
    ) -> None:
        message = {"entry": entry, "device": device, "entity": entity, "state": _finite(state), "available": available}
        if request is not None:
            message["request"] = request
        value = json.dumps([message["state"], available], sort_keys=True, separators=(",", ":"), allow_nan=False)
        await self._send(entry, "state", encode(message), (device, entity), value, request)

    async def fire(
        self, entry: str, name: str, data: dict[str, Any], device: str | None = None, entity: str | None = None
    ) -> None:
        message = {"entry": entry, "device": device, "entity": entity, "name": name, "data": data}
        await self._send(entry, "event", encode(_without_none(message)))

    async def _send(
        self,
        entry: str,
        topic: str,
        payload: bytes,
        key: tuple[str, str] | None = None,
        value: str = "",
        request: str | None = None,
    ) -> None:
        if self._queued >= MAX_PUBLICATIONS or self._queued_bytes + len(payload) > MAX_QUEUED_BYTES:
            raise PublishError("Publication queue full")
        if entry not in self._entries:
            self._entries[entry] = _Publications()
        stream = self._entries[entry]
        self._queued += 1
        self._peak = max(self._peak, self._queued)
        self._queued_bytes += len(payload)
        try:
            if stream.start is not None:
                if request == stream.start:
                    stream.ready.clear()
                else:
                    await stream.ready.wait()
            async with stream.lock:
                if self._entries.get(entry) is not stream:
                    raise PublishError("Entry restarted")
                if topic == "devices":
                    stream.sent.clear()
                if key is not None:
                    if request is None and stream.sent.get(key) == value:
                        self._suppressed += 1
                        return
                    stream.sent.pop(key, None)
                await self._publish(self._prefix + topic, payload)
                self._sent_bytes += len(payload)
                if key is not None and len(stream.sent) < MAX_STATES:
                    stream.sent[key] = value
        finally:
            self._queued -= 1
            self._queued_bytes -= len(payload)

    def take_counters(self) -> dict[str, int]:
        counters = {"sent_bytes": self._sent_bytes, "suppressed": self._suppressed, "peak": self._peak}
        self._suppressed = self._sent_bytes = 0
        self._peak = self._queued
        return counters

    async def log(
        self,
        level: str,
        message: str,
        entry: str | None = None,
        *,
        device: str | None = None,
        reason: str | None = None,
        code: str | None = None,
        details: dict[str, Any] | None = None,
    ) -> None:
        if level not in LOG_LEVELS:
            raise ValueError(f"unknown log level {level!r}")
        text = "".join(" " if unicodedata.category(c) == "Cc" else c for c in message)[:LOG_LENGTH]
        payload = {"level": level, "entry": entry, "device": device, "message": text}
        payload.update(_failure(reason, code, details))
        await self._publish(self._prefix + "log", encode(_without_none(payload)))

    async def notify(
        self,
        key: str,
        title: str | dict[str, str],
        *,
        level: str = "warning",
        audience: str = "admin",
        entry: str | None = None,
        device: str | None = None,
    ) -> None:
        if not NOTICE_KEY.fullmatch(key):
            raise ValueError(f"invalid notification key {key!r}")
        if level not in LOG_LEVELS or audience not in AUDIENCES:
            raise ValueError("unknown notification level or audience")
        if device is not None and entry is None:
            raise ValueError("a device needs its entry")
        if isinstance(title, str):
            title = {"en": title}
        if set(title) - {"en", "it"} or "en" not in title:
            raise ValueError("title needs en and may add it")
        texts = {lang: _title(text) for lang, text in title.items()}
        message = {"key": key, "level": level, "title": texts, "audience": audience, "entry": entry, "device": device}
        payload = encode(_without_none(message))
        if self._notices.get(key) == payload:
            return
        if await self._notify(key, payload) and (key in self._notices or len(self._notices) < MAX_NOTICES):
            self._notices[key] = payload

    async def notify_clear(self, key: str) -> None:
        if key in self._notices and await self._notify(key, encode({"key": key, "clear": True})):
            del self._notices[key]

    async def _notify(self, key: str, payload: bytes) -> bool:
        try:
            await self._publish(self._prefix + "notify", payload)
        except PublishError as error:
            log.warning("notification %s not sent (%s)", key, type(error).__name__)
            return False
        return True

    async def update_entry(self, entry: str, data: dict[str, Any]) -> None:
        request_id = uuid.uuid4().hex
        deadline = now_ms() + int(self.update_deadline * 1000)
        future = asyncio.get_running_loop().create_future()
        self._pending[request_id] = future
        try:
            while (remaining := deadline - now_ms()) > 0:
                expires = now_ms() + min(int(self.request_timeout * 1000), remaining)
                try:
                    await self._publish(
                        self._prefix + "entry/update",
                        encode({"id": request_id, "expires": expires, "entry": entry, "data": data}),
                        response_topic=f"{self._prefix}reply/{request_id}",
                        correlation=request_id.encode(),
                        expiry=math.ceil((expires - now_ms()) / 1000),
                    )
                except PublishError as error:
                    log.warning("entry/update %s not sent: %s", request_id, error)
                try:
                    reply = await asyncio.wait_for(asyncio.shield(future), max(expires - now_ms(), 0) / 1000)
                except TimeoutError:
                    log.warning("entry/update %s got no reply, retrying", request_id)
                    continue
                if reply.get("type") == "ok":
                    return
                raise PluginError(str(reply.get("message", "Entry update failed")))
            raise PluginError("Entry update timed out")
        finally:
            self._pending.pop(request_id, None)

    def _on_reply(self, request_id: str, payload: bytes) -> None:
        future = self._pending.get(request_id)
        if future is None or future.done():
            return
        try:
            reply = json.loads(payload)
        except ValueError:
            log.warning("dropping malformed reply to %s", request_id)
            return
        if isinstance(reply, dict):
            future.set_result(reply)

    async def _reply(self, kind: str, request: dict[str, Any], request_id: str, expires: int) -> dict[str, Any]:
        cached = self._replies.get(request_id)
        if cached is not None:
            return await asyncio.shield(cached[1])
        now = now_ms()
        for expired in [k for k, (at, _) in self._replies.items() if at <= now]:
            del self._replies[expired]
        if len(self._replies) >= CACHE_SIZE or self._handlers >= MAX_HANDLERS:
            log.warning("busy, rejecting %s request", kind)
            return {"type": "error", "message": "Busy"}
        future = asyncio.get_running_loop().create_future()
        self._replies[request_id] = (expires, future)
        self._handlers += 1
        try:
            reply = await self._handle(kind, request)
        except BaseException:
            future.cancel()
            self._replies.pop(request_id, None)
            raise
        finally:
            self._handlers -= 1
        future.set_result(reply)
        return reply

    async def _handle(self, kind: str, request: dict[str, Any]) -> dict[str, Any]:
        request_id = str(request["id"])
        try:
            match kind:
                case "setup":
                    result = await self.plugin.setup(
                        request.get("data") or {}, request.get("context"), str(request.get("callback") or "")
                    )
                    return _setup_reply(result)
                case "start":
                    self._reset(request["entry"])
                    self._entries[request["entry"]] = _Publications(request_id)
                    await self.plugin.start(request["entry"], request.get("data") or {}, request_id)
                case "stop":
                    await self.plugin.stop(request["entry"])
                    self._reset(request["entry"])
                case "command":
                    await self.plugin.command(
                        request["entry"],
                        request["device"],
                        request["entity"],
                        request["name"],
                        request.get("data") or {},
                        request_id,
                    )
            return {"type": "ok"}
        except PluginError as error:
            return {"type": "error", "message": str(error), **_failure(error.reason, error.code, error.details)}
        except PublishError as error:
            log.warning("%s request %s failed to publish: %s", kind, request_id, error)
            return {"type": "error", "message": "Publish failed"}
        except Exception as error:  # noqa: BLE001
            log.error(
                "%s request failed: %s\n%s",
                kind,
                type(error).__name__,
                "".join(traceback.format_tb(error.__traceback__)),
            )
            return {"type": "error", "message": "Internal error"}


NOTICE_KEY = re.compile(r"[A-Za-z0-9_.-]{1,64}")


def _title(text: str) -> str:
    cleaned = " ".join("".join(" " if unicodedata.category(c) in ("Cc", "Cf") else c for c in text).split())
    if not cleaned:
        raise ValueError("empty notification title")
    return cleaned[:TITLE_LENGTH]


class Problem:
    def __init__(self, hub: Hub, entry: str):
        self.hub = hub
        self.entry = entry
        self.message: str | None = None

    async def report(
        self,
        level: str,
        message: str,
        *,
        reason: str | None = None,
        code: str | None = None,
        details: dict[str, Any] | None = None,
    ) -> None:
        if message != self.message and await self._log(level, message, reason=reason, code=code, details=details):
            self.message = message

    async def clear(self, message: str = "Connected again") -> None:
        if self.message is not None and await self._log("info", message):
            self.message = None

    async def _log(self, level: str, message: str, **failure: Any) -> bool:
        try:
            await self.hub.log(level, message, self.entry, **failure)
        except PublishError as error:
            log.warning("entry %s: log not sent (%s)", self.entry, error)
            return False
        return True
