import asyncio
import logging
import os
import ssl
import time
from collections import defaultdict
from collections.abc import Awaitable, Callable
from contextlib import suppress
from importlib.metadata import version
from typing import Any, TypeVar

import httpx
from casona_plugin import Device, Done, Form, Hub, Plugin, PluginError, Problem, polls

from casona_resideo.client import API, LOGIN, AuthError, Client, ResideoError, SignInError, Tokens, Unreachable
from casona_resideo.mapping import (
    applied,
    available,
    mode_command,
    setpoint_changes,
    setpoint_commands,
    states,
    thermostats,
    to_device,
)

log = logging.getLogger("casona_resideo")

POLL = 120.0
INVENTORY_EVERY = 15
READBACK = 8.0
REFRESH_MARGIN = 300.0
SAVE_WAIT = 5.0

METHODS = ("password", "browser", "token")
CAPTCHA = "Resideo asked for a CAPTCHA: sign in with your browser"
LOCKED = "Resideo blocked sign-in after too many attempts: sign in with your browser"
FLOW = "Resideo's sign-in page did not answer as expected: sign in with your browser"
WRONG = "Sign-in refused: wrong email or password"
PASTE = "That isn't the address Resideo opened after sign-in"
STATE = "That address belongs to another sign-in: sign in again"
EXPIRED = "Sign-in expired or already used: sign in again"
DECLINED = "Resideo did not finish the sign-in: sign in again"
TOKEN = "Sign-in refused: the refresh token was not accepted"
NO_THERMOSTATS = "No thermostats in this Resideo Connect account"
NO_LIST = "Resideo could not list this account's devices"
SET_UP_AGAIN = "Sign-in refused: set the connection up again"

MANIFEST = {
    "version": version("casona-resideo"),
    "setup": {
        "type": "object",
        "properties": {"method": {"type": "string", "enum": list(METHODS), "title": "Sign-in method"}},
        "required": ["method"],
        "additionalProperties": False,
    },
}


def _form(properties: dict[str, Any], **extra: Any) -> dict[str, Any]:
    return {
        "type": "object",
        **extra,
        "properties": properties,
        "required": list(properties),
        "additionalProperties": False,
    }


PASSWORD_FORM = _form(
    {
        "email": {"type": "string", "minLength": 3, "maxLength": 254, "title": "Email"},
        "password": {"type": "string", "minLength": 1, "maxLength": 256, "title": "Password", "writeOnly": True},
    }
)
TOKEN_FORM = _form(
    {
        "refresh_token": {
            "type": "string",
            "minLength": 1,
            "maxLength": 4096,
            "title": "Refresh token",
            "writeOnly": True,
        }
    }
)

SIGN_IN = {
    "credentials": (WRONG, "wrong_credentials"),
    "captcha": (CAPTCHA, "other"),
    "locked": (LOCKED, "rate_limited"),
    "flow": (FLOW, "other"),
    "paste": (PASTE, "unsupported"),
    "state": (STATE, "unsupported"),
    "refused": (DECLINED, "wrong_credentials"),
}

T = TypeVar("T")


def _failure(error: ResideoError, reason: str) -> dict[str, Any]:
    if isinstance(error, Unreachable):
        return {"reason": reason, "code": str(error)[:31]}
    code = f"http.{error.status}" if error.status else type(error).__name__
    details = {"upstream_status": error.status} if error.status else None
    return {"reason": reason, "code": code, "details": details}


def _transient(error: ResideoError) -> bool:
    return isinstance(error, Unreachable) or error.status == 429 or (error.status or 0) >= 500


def _problem(error: ResideoError, refused: str, later: str) -> tuple[str, str, dict[str, Any]]:
    if isinstance(error, AuthError) or error.status == 403:
        return "error", refused, _failure(error, "wrong_credentials")
    if error.status == 429:
        return "warning", f"Resideo is rate-limiting requests; {later}", _failure(error, "rate_limited")
    if _transient(error):
        return "warning", "Cannot reach Resideo", _failure(error, "connection_lost")
    return "warning", "Resideo rejected the request", _failure(error, "other")


def _error(problem: tuple[str, str, dict[str, Any]]) -> PluginError:
    return PluginError(problem[1], **problem[2])


def _runtime(error: ResideoError) -> tuple[str, str, dict[str, Any]]:
    return _problem(error, SET_UP_AGAIN, "retrying later")


def _setup_error(error: ResideoError, refused: str) -> PluginError:
    if isinstance(error, SignInError):
        message, reason = SIGN_IN.get(str(error), SIGN_IN["flow"])
        return PluginError(message, reason=reason, code=str(error))
    return _error(_problem(error, refused, "try again later"))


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
        self.inventory: dict[str, dict[str, str]] = {}
        self.configs: dict[str, dict[str, Any]] = {}
        self.shadows: dict[str, dict[str, Any]] = {}
        self.announced: list[Device] | None = None
        self.task: asyncio.Task[None] | None = None
        self.readbacks: dict[str, asyncio.TimerHandle] = {}
        self.reading: set[asyncio.Task[None]] = set()
        self.stopped = False
        self.problem = Problem(hub, entry)

    async def access(self, stale: str | None = None) -> str:
        async with self.lock:
            tokens = self.tokens
            margin = min(REFRESH_MARGIN, tokens.lifetime / 2) if tokens else 0
            if tokens and tokens.access != stale and tokens.expires_at - margin > time.time():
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

    async def refresh(self, request: str | None = None, inventory: bool = False) -> None:
        async with self.writing:
            if inventory or not self.inventory:
                self.inventory, _ = thermostats(await self.call(self.client.accounts))
            for mac in self.inventory:
                if mac not in self.configs:
                    self.configs[mac] = await self.call(lambda access, m=mac: self.client.configuration(access, m))
                self.shadows[mac] = await self.call(lambda access, m=mac: self.client.shadow(access, m))
            for mac in list(self.shadows):
                if mac not in self.inventory:
                    self.shadows.pop(mac)
                    self.configs.pop(mac, None)
            devices = [self.device(mac) for mac in self.inventory]
            if request is not None or devices != self.announced:
                await self.hub.publish_devices(self.entry, devices, request)
                self.announced = devices
            for mac in self.inventory:
                await self.publish(mac, request)

    def device(self, mac: str) -> Device:
        return to_device(mac, self.inventory[mac], self.configs[mac], self.shadows[mac])

    async def publish(self, mac: str, request: str | None = None, up: bool = True) -> None:
        config, shadow = self.configs[mac], self.shadows[mac]
        values = states(config, shadow)
        ok = up and available(shadow)
        for entity in self.device(mac).entities:
            await self.hub.publish_state(self.entry, mac, entity.key, values[entity.key], ok, request)

    async def run(self) -> None:
        count = 0
        async for tick in polls(POLL, retry_max=8 * POLL, stagger=False):
            count += 1
            try:
                await self.refresh(inventory=count % INVENTORY_EVERY == 0)
            except ResideoError as error:
                tick.failed(error.retry_after)
                log.warning("entry %s: poll failed (%s)", self.entry, error)
                for mac in self.shadows:
                    with suppress(Exception):
                        await self.publish(mac, up=False)
                level, message, failure = _runtime(error)
                await self.problem.report(level, message, **failure)
            except Exception as error:  # noqa: BLE001
                tick.failed()
                log.warning("entry %s: poll failed (%s)", self.entry, type(error).__name__)
            else:
                await self.problem.clear()

    async def command(self, mac: str, entity: str, name: str, data: dict[str, Any], request: str) -> None:
        async with self.writing:
            await self._command(mac, entity, name, data, request)

    async def _command(self, mac: str, entity: str, name: str, data: dict[str, Any], request: str) -> None:
        if entity != "thermostat" or mac not in self.shadows:
            raise PluginError("Unknown entity", reason="unsupported", code="unknown_entity")
        config, shadow = self.configs[mac], self.shadows[mac]
        if name == "set_setpoints":
            commands = setpoint_commands(shadow, setpoint_changes(config, shadow, data))
        elif name == "set_mode":
            commands = [mode_command(config, data.get("mode"))]
        else:
            raise PluginError("Unknown command", reason="unsupported", code="unknown_command")
        sent = False
        try:
            for command, body in commands:
                await self.call(lambda access, c=command, b=body: self.client.change(access, mac, c, b))
                sent = True
                shadow = applied(shadow, command, body)
        except ResideoError as error:
            log.warning("entry %s: command %s failed (%s)", self.entry, name, error)
            raise _error(_problem(error, SET_UP_AGAIN, "try again later")) from None
        finally:
            if sent:
                self.shadows[mac] = shadow
                self.read_back(mac)
        await self.publish(mac, request)

    def read_back(self, mac: str) -> None:
        if self.stopped:
            return
        if mac in self.readbacks:
            self.readbacks[mac].cancel()
        self.readbacks[mac] = asyncio.get_running_loop().call_later(READBACK, self._spawn, mac)

    def _spawn(self, mac: str) -> None:
        self.readbacks.pop(mac, None)
        if self.stopped:
            return
        task = asyncio.create_task(self._read_back(mac))
        self.reading.add(task)
        task.add_done_callback(self.reading.discard)

    async def _read_back(self, mac: str) -> None:
        try:
            async with self.writing:
                if mac in self.shadows:
                    self.shadows[mac] = await self.call(lambda access: self.client.shadow(access, mac))
                    await self.publish(mac)
        except ResideoError as error:
            log.info("entry %s: read-back failed (%s)", self.entry, error)

    def cancel(self) -> list[asyncio.Task[None]]:
        self.stopped = True
        for handle in self.readbacks.values():
            handle.cancel()
        self.readbacks.clear()
        tasks = [t for t in (self.task, *self.reading) if t is not None]
        for task in tasks:
            task.cancel()
        return tasks


class ResideoPlugin(Plugin):
    manifest = MANIFEST

    def __init__(
        self, login: str | None = None, api: str | None = None, transport: httpx.AsyncBaseTransport | None = None
    ):
        self.login = login or os.environ.get("RESIDEO_LOGIN") or LOGIN
        self.api = api or os.environ.get("RESIDEO_API") or API
        self._transport = transport
        self._http: httpx.AsyncClient | None = None
        self.accounts: dict[str, Account] = {}
        self.locks: defaultdict[str, asyncio.Lock] = defaultdict(asyncio.Lock)

    def _session(self) -> httpx.AsyncClient:
        if self._transport is not None:
            return httpx.AsyncClient(transport=self._transport)
        return httpx.AsyncClient(verify=ssl.create_default_context(), trust_env=False)

    def client(self) -> Client:
        if self._http is None:
            self._http = self._session()
        return Client(self._http, self._session, self.login, self.api)

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Form | Done:
        client = self.client()
        if not isinstance(context, dict):
            method = data.get("method")
            if method == "password":
                return Form(PASSWORD_FORM, {"method": method})
            if method == "token":
                return Form(TOKEN_FORM, {"method": method})
            if method == "browser":
                start = client.authorize()
                schema = _form(
                    {"redirect": {"type": "string", "minLength": 1, "maxLength": 4096, "title": "Redirect address"}},
                    **{"x-sign-in": start.url},
                )
                return Form(schema, {"method": method, "verifier": start.verifier, "state": start.state})
            raise PluginError("Unknown sign-in method", reason="unsupported", code="unknown_method")
        try:
            tokens = await self._sign_in(client, data, context)
        except ResideoError as error:
            log.info("setup: sign-in failed (%s)", error)
            raise _setup_error(error, TOKEN if context.get("method") == "token" else EXPIRED) from None
        try:
            found, places = thermostats(await client.accounts(tokens.access))
        except ResideoError as error:
            log.warning("setup: account listing failed (%s)", error)
            if error.status == 429:
                raise _error(_problem(error, SET_UP_AGAIN, "try again later")) from None
            raise PluginError(NO_LIST, **_failure(error, "other")) from None
        if not found:
            raise PluginError(NO_THERMOSTATS, reason="unsupported", code="no_thermostats")
        return Done(title=(places[0] if places else "Resideo")[:64], data={"refresh_token": tokens.refresh})

    @staticmethod
    async def _sign_in(client: Client, data: dict[str, Any], context: dict[str, Any]) -> Tokens:
        method = context.get("method")
        if method == "password":
            return await client.sign_in(str(data["email"]).strip(), str(data["password"]))
        if method == "token":
            return await client.refresh(str(data["refresh_token"]).strip())
        code = client.code_from(str(data["redirect"]), context["state"])
        return await client.exchange(code, context["verifier"])

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        if not isinstance(data.get("refresh_token"), str) or "key" in data:
            raise PluginError(SET_UP_AGAIN, reason="wrong_credentials", code="old_entry")
        async with self.locks[entry]:
            await self._start(entry, data, request)

    async def _start(self, entry: str, data: dict[str, Any], request: str) -> None:
        account = self.accounts.get(entry)
        if account is None:
            account = Account(self.hub, entry, data, self.client())
            self.accounts[entry] = account
        try:
            await account.refresh(request, inventory=True)
        except ResideoError as error:
            log.warning("entry %s: start failed (%s)", entry, error)
            raise _error(_runtime(error)) from None
        if self.accounts.get(entry) is not account:
            raise PluginError("Entry stopped")
        if account.task is None:
            account.task = asyncio.create_task(account.run())

    async def stop(self, entry: str) -> None:
        async with self.locks[entry]:
            account = self.accounts.pop(entry, None)
            if account is None:
                return
            for task in account.cancel():
                with suppress(asyncio.CancelledError):
                    await task
            async with account.writing:
                if account.saving is not None:
                    with suppress(asyncio.CancelledError):
                        await account.saving

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        account = self.accounts.get(entry)
        if account is None:
            raise PluginError("Entry not started")
        await account.command(device, entity, name, data, request)
