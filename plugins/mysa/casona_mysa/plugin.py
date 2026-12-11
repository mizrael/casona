import asyncio
import logging
import random
import re
from collections import defaultdict
from contextlib import suppress
from importlib.metadata import version
from typing import Any

import aiohttp
from casona_plugin import Device, Done, Entity, Form, Hub, Plugin, PluginError, Problem, PublishError
from pymysa import (
    AuthenticationError,
    MysaAccount,
    MysaAuth,
    MysaDevice,
    MysaError,
    UnsupportedCommand,
    ValueRefused,
)

log = logging.getLogger("casona_mysa")

POLL_INTERVAL = 60.0
MAX_BACKOFF = 900.0
FAILURES_BEFORE_UNAVAILABLE = 3
HTTP_TIMEOUT = 15.0
SETUP_TIMEOUT = 25.0
START_TIMEOUT = 25.0
COMMAND_TIMEOUT = 9.5
MODES = ("off", "heat")
UNIT = "°C"
THERMOSTAT = "thermostat"
HUMIDITY = "humidity"
STATUS = re.compile(r"returned (\d{3})")
CODE = re.compile(r"\b(\w+(?:Exception|Error))\b")
WRONG_LOGIN = re.compile(r"NotAuthorizedException|UserNotFoundException")
THROTTLED = re.compile(r"returned 429|TooManyRequestsException|ThrottlingException")
SIGN_IN_REFUSED = "Sign-in refused: set the account up again"
CANNOT_REACH = "Cannot reach Mysa"
RATE_LIMITED = "Mysa is rate-limiting requests; "

MANIFEST = {
    "version": version("casona-mysa"),
    "setup": {
        "type": "object",
        "properties": {
            "email": {"type": "string", "title": "Email", "minLength": 3, "maxLength": 254},
            "password": {"type": "string", "title": "Password", "format": "password", "minLength": 1, "maxLength": 256},
        },
        "required": ["email", "password"],
    },
    "events": {},
}


def _session() -> aiohttp.ClientSession:
    return aiohttp.ClientSession(timeout=aiohttp.ClientTimeout(total=HTTP_TIMEOUT))


def _reason(error: BaseException) -> str:
    if not isinstance(error, MysaError):
        return type(error).__name__
    match = STATUS.search(str(error)) or CODE.search(str(error))
    return f"{type(error).__name__} {match.group(1)}" if match else type(error).__name__


def _rate_limited(error: BaseException) -> bool:
    return isinstance(error, MysaError) and THROTTLED.search(str(error)) is not None


def _problem(error: BaseException) -> tuple[str, str]:
    if _rate_limited(error):
        return "warning", RATE_LIMITED + "retrying later"
    if isinstance(error, AuthenticationError):
        return "error", SIGN_IN_REFUSED
    return "warning", CANNOT_REACH


def _labels(homes: dict[str, Any]) -> dict[str, str]:
    labels: dict[str, str] = {}
    for home_id, home in homes.items():
        base = (home.name or "Home").strip()[:64] or "Home"
        label, n = base, 2
        while label in labels:
            label, n = f"{base} ({n})", n + 1
        labels[label] = home_id
    return labels


def _supported(device: MysaDevice) -> bool:
    return not device.model.startswith("AC") and bool(device.modes)


def _heat(device: MysaDevice, data: dict[str, Any]) -> float:
    if data.get("cool") is not None:
        raise PluginError("This thermostat only heats")
    heat = data.get("heat")
    if not isinstance(heat, int | float) or isinstance(heat, bool):
        raise PluginError("Heat setpoint required")
    low, high = device.min_setpoint, device.max_setpoint
    if (low is not None and heat < low) or (high is not None and heat > high):
        raise PluginError(f"Heat setpoint must be between {low} and {high}")
    return float(heat)


def _thermostat(device: MysaDevice) -> dict[str, Any] | None:
    mode = device.mode
    if mode not in MODES:
        return None
    state: dict[str, Any] = {"current": device.current_temperature, "mode": mode, "unit": UNIT}
    if mode == "heat":
        state["heat_setpoint"] = device.heat_setpoint
    return state


class Account:
    def __init__(self, hub: Hub, entry: str, data: dict[str, Any]):
        self.hub = hub
        self.entry = entry
        self.data = dict(data)
        self.session = _session()
        self.auth = MysaAuth.from_refresh_token(data["username"], data["refresh_token"], session=self.session)
        self.account = MysaAccount(self.auth, self.session, homes=[data["home"]])
        self.devices: dict[str, MysaDevice] = {}
        self.sent: dict[tuple[str, str], tuple[Any, bool]] = {}
        self.failures = 0
        self.skipped = 0
        self.problem = Problem(hub, entry)
        self.poller: asyncio.Task[None] | None = None
        self.commands = asyncio.Lock()

    async def load(self) -> None:
        await self.account.discover()
        await self.account.refresh()
        self.devices = {}
        self.skipped = 0
        for device in self.account.devices.values():
            if _supported(device):
                self.devices[device.id] = device
            else:
                self.skipped += 1
                log.info("entry %s: skipping unsupported model %s", self.entry, device.model)

    async def log_skipped(self) -> None:
        if not self.skipped:
            return
        noun = "thermostat" if self.skipped == 1 else "thermostats"
        try:
            await self.hub.log("info", f"Skipped {self.skipped} {noun} Casona does not support", self.entry)
        except PublishError as error:
            log.warning("entry %s: log not sent (%s)", self.entry, error)

    def device_list(self) -> list[Device]:
        return [
            Device(
                key=d.id,
                name=d.name,
                model=d.model,
                manufacturer="Mysa",
                entities=[
                    Entity(THERMOSTAT, "thermostat", "Thermostat"),
                    Entity(HUMIDITY, "sensor", "Humidity", "%"),
                ],
            )
            for d in self.devices.values()
        ]

    async def announce(self, request: str) -> None:
        await self.hub.publish_devices(self.entry, self.device_list(), request)
        await self.publish(request)
        if self.poller is None or self.poller.done():
            self.poller = asyncio.create_task(self._poll())

    async def publish(self, request: str | None = None, only: str | None = None) -> None:
        healthy = self.failures < FAILURES_BEFORE_UNAVAILABLE
        for device in self.devices.values():
            if only is not None and device.id != only:
                continue
            online = healthy and device.available
            thermostat = _thermostat(device) if online else None
            humidity = device.humidity if online else None
            for key, value in ((THERMOSTAT, thermostat), (HUMIDITY, humidity)):
                current = (value, online and value is not None)
                ref = (device.id, key)
                if request is None and self.sent.get(ref) == current:
                    continue
                await self.hub.publish_state(self.entry, device.id, key, current[0], current[1], request)
                self.sent[ref] = current

    async def stop(self) -> None:
        if self.poller is not None:
            self.poller.cancel()
            with suppress(asyncio.CancelledError):
                await self.poller
        await self.account.aclose()
        await self.session.close()

    async def command(self, device_key: str, entity: str, name: str, data: dict[str, Any], request: str) -> None:
        device = self.devices.get(device_key)
        if device is None or entity != THERMOSTAT:
            raise PluginError("Unknown entity")
        match name:
            case "set_setpoints":
                heat = _heat(device, data)
                field, value = "target_temperature", heat
            case "set_mode":
                mode = data.get("mode")
                if mode not in MODES:
                    raise PluginError("This thermostat supports only off and heat")
                field, value = "mode", mode
            case _:
                raise PluginError("Unknown command")
        async with self.commands:
            try:
                async with asyncio.timeout(COMMAND_TIMEOUT):
                    await device._set(field, value, wait=True)
            except UnsupportedCommand:
                raise PluginError("This thermostat does not support that") from None
            except ValueRefused:
                raise PluginError("The thermostat refused that value") from None
            except (MysaError, TimeoutError, aiohttp.ClientError) as error:
                log.warning("entry %s: command %s failed (%s)", self.entry, name, _reason(error))
                if _rate_limited(error):
                    raise PluginError(RATE_LIMITED + "try again later") from None
                raise PluginError("Mysa did not accept the command") from None
        applied = device.mode == value if field == "mode" else device.heat_setpoint == value
        if not applied:
            await self.publish(only=device.id)
            raise PluginError("The thermostat did not apply the change")
        await self.publish(request=request, only=device.id)

    async def _poll(self) -> None:
        await self._persist_token()
        delay = POLL_INTERVAL
        while True:
            await asyncio.sleep(delay * random.uniform(0.9, 1.1))
            try:
                async with asyncio.timeout(HTTP_TIMEOUT * 2):
                    await self.account.refresh()
            except (MysaError, TimeoutError, aiohttp.ClientError) as error:
                self.failures += 1
                delay = min(MAX_BACKOFF, POLL_INTERVAL * 2**self.failures)
                if isinstance(error, AuthenticationError):
                    self.failures = max(self.failures, FAILURES_BEFORE_UNAVAILABLE)
                    log.warning(
                        "entry %s: Mysa refused the session (%s); set the account up again if it persists",
                        self.entry,
                        _reason(error),
                    )
                else:
                    log.warning("entry %s: poll failed (%s), retrying in %.0f s", self.entry, _reason(error), delay)
                if self.failures >= FAILURES_BEFORE_UNAVAILABLE:
                    await self.problem.report(*_problem(error))
            else:
                self.failures = 0
                delay = POLL_INTERVAL
                await self.problem.clear()
            try:
                await self.publish()
            except PublishError as error:
                log.warning("entry %s: state not published (%s)", self.entry, error)
            await self._persist_token()

    async def _persist_token(self) -> None:
        tokens = self.auth.tokens
        if tokens is None or tokens.refresh_token == self.data["refresh_token"]:
            return
        data = {**self.data, "refresh_token": tokens.refresh_token}
        try:
            await self.hub.update_entry(self.entry, data)
        except PluginError as error:
            log.warning("entry %s: refreshed token not saved (%s)", self.entry, error)
            return
        self.data = data
        log.info("entry %s: refreshed token saved", self.entry)


class MysaPlugin(Plugin):
    manifest = MANIFEST

    def __init__(self) -> None:
        self.accounts: dict[str, Account] = {}
        self.locks: defaultdict[str, asyncio.Lock] = defaultdict(asyncio.Lock)
        self.saving: set[asyncio.Task[None]] = set()

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Form | Done:
        if isinstance(context, dict):
            return self._pick_home(data, context)
        email, password = data.get("email"), data.get("password")
        if not isinstance(email, str) or not isinstance(password, str) or not email.strip() or not password:
            raise PluginError("Email and password are required")
        email = email.strip()
        async with _session() as session:
            auth = MysaAuth(email, password, session=session)
            del password
            try:
                async with asyncio.timeout(SETUP_TIMEOUT):
                    await auth.login()
                    homes = await MysaAccount(auth, session).list_homes()
            except AuthenticationError as error:
                if WRONG_LOGIN.search(str(error)):
                    raise PluginError("Sign-in refused: wrong email or password") from None
                log.info("setup: Mysa refused the login (%s)", _reason(error))
                if _rate_limited(error):
                    raise PluginError(RATE_LIMITED + "try again later") from None
                raise PluginError("Mysa refused the sign-in; try again later") from None
            except Exception as error:  # noqa: BLE001
                log.info("setup: cannot reach Mysa (%s)", _reason(error))
                if _rate_limited(error):
                    raise PluginError(RATE_LIMITED + "try again later") from None
                raise PluginError(CANNOT_REACH) from None
            tokens = auth.tokens
        if tokens is None:
            raise PluginError("Mysa returned no session")
        if not homes:
            raise PluginError("This Mysa account has no homes")
        labels = _labels(dict(homes))
        if len(labels) == 1:
            label, home = next(iter(labels.items()))
            return self._done(email, tokens.refresh_token, label, home)
        return Form(
            schema={
                "type": "object",
                "properties": {"home": {"type": "string", "title": "Home", "enum": list(labels)}},
                "required": ["home"],
            },
            context={"username": email, "refresh_token": tokens.refresh_token, "homes": labels},
        )

    def _pick_home(self, data: dict[str, Any], context: dict[str, Any]) -> Done:
        homes = context.get("homes")
        label = data.get("home")
        if not isinstance(homes, dict) or not isinstance(label, str) or label not in homes:
            raise PluginError("Pick one of the listed homes")
        return self._done(str(context["username"]), str(context["refresh_token"]), label, str(homes[label]))

    @staticmethod
    def _done(username: str, refresh_token: str, label: str, home: str) -> Done:
        return Done(title=label, data={"username": username, "refresh_token": refresh_token, "home": home})

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        if not all(isinstance(data.get(k), str) and data[k] for k in ("username", "refresh_token", "home")):
            raise PluginError("Entry data is incomplete; set the account up again")
        async with self.locks[entry]:
            account = self.accounts.get(entry)
            if account is not None and account.data != data:
                await self._stop(entry)
                account = None
            if account is None:
                account = Account(self.hub, entry, data)
                try:
                    async with asyncio.timeout(START_TIMEOUT):
                        await account.load()
                except (MysaError, TimeoutError, aiohttp.ClientError) as error:
                    await self._discard(account)
                    log.warning("entry %s: start failed (%s)", entry, _reason(error))
                    raise PluginError(_problem(error)[1]) from None
                self.accounts[entry] = account
                await account.log_skipped()
            await account.announce(request)

    async def stop(self, entry: str) -> None:
        async with self.locks[entry]:
            await self._stop(entry)

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        account = self.accounts.get(entry)
        if account is None:
            raise PluginError("Entry not started")
        await account.command(device, entity, name, data, request)

    async def _discard(self, account: Account) -> None:
        await account.stop()
        task = asyncio.create_task(account._persist_token())
        self.saving.add(task)
        task.add_done_callback(self.saving.discard)

    async def _stop(self, entry: str) -> None:
        account = self.accounts.pop(entry, None)
        if account is not None:
            await account.stop()
