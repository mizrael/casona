import asyncio
import logging
import os
import ssl
import time
from collections.abc import Awaitable, Callable
from contextlib import suppress
from importlib.metadata import version
from typing import Any, TypeVar

import httpx
from casona_plugin import Device, Done, Hub, Plugin, PluginError, Problem, Redirect, polls

from casona_resideo.client import DEFAULT_API, AuthError, Client, ResideoError, Tokens, Unreachable
from casona_resideo.mapping import available, mode_change, setpoints_change, states, thermostats, to_device

log = logging.getLogger("casona_resideo")

POLL = 120.0
REFRESH_MARGIN = 60.0
SAVE_WAIT = 5.0
PORTAL = "https://developer.honeywellhome.com"

MANIFEST = {
    "version": version("casona-resideo"),
    "setup": {
        "type": "object",
        "properties": {
            "consumer_key": {"type": "string", "minLength": 1, "maxLength": 256, "title": "Consumer key"},
            "consumer_secret": {"type": "string", "minLength": 1, "maxLength": 256, "title": "Consumer secret"},
        },
        "required": ["consumer_key", "consumer_secret"],
        "additionalProperties": False,
    },
    "oauth": {"portal": PORTAL},
}

T = TypeVar("T")


def _failure(error: ResideoError, reason: str) -> dict[str, Any]:
    if isinstance(error, Unreachable):
        return {"reason": reason, "code": str(error)[:31]}
    code = f"http.{error.status}" if error.status else type(error).__name__
    details = {"upstream_status": error.status} if error.status else None
    return {"reason": reason, "code": code, "details": details}


def _problem(error: ResideoError, refused: str, later: str) -> tuple[str, str, dict[str, Any]]:
    if isinstance(error, AuthError) or error.status in (401, 403):
        return "error", refused, _failure(error, "wrong_credentials")
    if error.status == 429:
        return "warning", f"Resideo is rate-limiting requests; {later}", _failure(error, "rate_limited")
    if isinstance(error, Unreachable) or (error.status or 0) >= 500:
        return "warning", "Cannot reach Resideo", _failure(error, "connection_lost")
    return "warning", "Resideo rejected the request", _failure(error, "other")


def _error(problem: tuple[str, str, dict[str, Any]]) -> PluginError:
    return PluginError(problem[1], **problem[2])


def _runtime(error: ResideoError) -> tuple[str, str, dict[str, Any]]:
    return _problem(error, "Sign-in refused: set the account up again", "retrying later")


class Account:
    def __init__(self, hub: Hub, entry: str, data: dict[str, Any], client: Client):
        self.hub = hub
        self.entry = entry
        self.data = data
        self.client = client
        self.tokens: Tokens | None = None
        self.lock = asyncio.Lock()
        self.writing = asyncio.Lock()
        self.saving: asyncio.Task[None] | None = None
        self.devices: dict[str, tuple[str, dict[str, Any]]] = {}
        self.announced: list[Device] | None = None
        self.task: asyncio.Task[None] | None = None
        self.problem = Problem(hub, entry)

    async def access(self, stale: str | None = None) -> str:
        async with self.lock:
            tokens = self.tokens
            if tokens and tokens.access != stale and tokens.expires_at - REFRESH_MARGIN > time.time():
                return tokens.access
            self.tokens = tokens = await self.client.refresh(self.data["refresh_token"])
            if tokens.refresh != self.data["refresh_token"]:
                self.data = {**self.data, "refresh_token": tokens.refresh}
                if self.saving is not None:
                    self.saving.cancel()
                self.saving = asyncio.create_task(self.save(self.data))
                await asyncio.wait({self.saving}, timeout=SAVE_WAIT)
            return tokens.access

    async def save(self, data: dict[str, Any]) -> None:
        try:
            await self.hub.update_entry(self.entry, data)
        except PluginError as error:
            log.warning("entry %s: refreshed token not saved (%s)", self.entry, error)

    async def call(self, fn: Callable[[str], Awaitable[T]]) -> T:
        access = await self.access()
        try:
            return await fn(access)
        except AuthError:
            return await fn(await self.access(stale=access))

    async def refresh(self, request: str | None = None) -> None:
        async with self.writing:
            self.devices = thermostats(await self.call(self.client.locations))
            devices = [to_device(key, device) for key, (_, device) in self.devices.items()]
            if request is not None or devices != self.announced:
                await self.hub.publish_devices(self.entry, devices, request)
                self.announced = devices
            for key, (_, device) in self.devices.items():
                await self.publish(key, device, request)

    async def publish(self, key: str, device: dict[str, Any], request: str | None = None, up: bool = True) -> None:
        values = states(device)
        ok = up and available(device)
        for entity in to_device(key, device).entities:
            await self.hub.publish_state(self.entry, key, entity.key, values[entity.key], ok, request)

    async def run(self) -> None:
        async for tick in polls(POLL, retry_max=8 * POLL, stagger=False):
            try:
                await self.refresh()
            except ResideoError as error:
                tick.failed(error.retry_after)
                log.warning("entry %s: poll failed (%s)", self.entry, error)
                for key, (_, device) in self.devices.items():
                    with suppress(Exception):
                        await self.publish(key, device, up=False)
                level, message, failure = _runtime(error)
                await self.problem.report(level, message, **failure)
            except Exception as error:  # noqa: BLE001
                tick.failed()
                log.warning("entry %s: poll failed (%s)", self.entry, type(error).__name__)
            else:
                await self.problem.clear()

    async def command(self, device: str, entity: str, name: str, data: dict[str, Any], request: str) -> None:
        async with self.writing:
            await self._command(device, entity, name, data, request)

    async def _command(self, device: str, entity: str, name: str, data: dict[str, Any], request: str) -> None:
        if entity != "thermostat" or device not in self.devices:
            raise PluginError("Unknown entity", reason="unsupported", code="unknown_entity")
        location, current = self.devices[device]
        if name == "set_setpoints":
            values = setpoints_change(current, data)
        elif name == "set_mode":
            values = mode_change(current, data.get("mode"))
        else:
            raise PluginError("Unknown command", reason="unsupported", code="unknown_command")
        try:
            await self.call(lambda access: self.client.change(access, location, device, values))
        except ResideoError as error:
            log.warning("entry %s: command %s failed (%s)", self.entry, name, error)
            raise _error(_problem(error, "Sign-in refused: set the account up again", "try again later")) from None
        current = {**current, "changeableValues": values}
        self.devices[device] = (location, current)
        await self.publish(device, current, request)


class ResideoPlugin(Plugin):
    manifest = MANIFEST

    def __init__(self, api: str | None = None, http: httpx.AsyncClient | None = None):
        self.api = api or os.environ.get("RESIDEO_API") or DEFAULT_API
        self._http = http
        self.accounts: dict[str, Account] = {}

    def client(self, key: str, secret: str) -> Client:
        if self._http is None:
            self._http = httpx.AsyncClient(verify=ssl.create_default_context(), trust_env=False)
        return Client(self._http, self.api, key, secret)

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Redirect | Done:
        if not isinstance(context, dict):
            if not callback.startswith("https://"):
                raise PluginError("Casona has no HTTPS address for the sign-in callback")
            key, secret = str(data["consumer_key"]).strip(), str(data["consumer_secret"]).strip()
            url = self.client(key, secret).authorize_url(callback)
            return Redirect(url=url, context={"key": key, "secret": secret, "callback": callback})
        code = data.get("code")
        if not isinstance(code, str) or not code:
            raise PluginError("Sign-in did not finish; try again")
        client = self.client(context["key"], context["secret"])
        try:
            tokens = await client.exchange(code, context["callback"])
            locations = await client.locations(tokens.access)
        except ResideoError as error:
            log.info("setup: sign-in failed (%s)", error)
            refused = "Sign-in refused: check the consumer key and secret"
            raise _error(_problem(error, refused, "try again later")) from None
        names = [str(loc.get("name")) for loc in locations if loc.get("name")]
        title = (names[0] if names else "Resideo")[:64]
        return Done(
            title=title, data={"key": context["key"], "secret": context["secret"], "refresh_token": tokens.refresh}
        )

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        account = self.accounts.get(entry)
        if account is None:
            account = Account(self.hub, entry, data, self.client(data["key"], data["secret"]))
            self.accounts[entry] = account
        try:
            await account.refresh(request)
        except ResideoError as error:
            log.warning("entry %s: start failed (%s)", entry, error)
            raise _error(_runtime(error)) from None
        if self.accounts.get(entry) is not account:
            raise PluginError("Entry stopped")
        if account.task is None:
            account.task = asyncio.create_task(account.run())

    async def stop(self, entry: str) -> None:
        account = self.accounts.pop(entry, None)
        if account is not None and account.task is not None:
            account.task.cancel()
            with suppress(asyncio.CancelledError):
                await account.task

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        account = self.accounts.get(entry)
        if account is None:
            raise PluginError("Entry not started")
        await account.command(device, entity, name, data, request)
