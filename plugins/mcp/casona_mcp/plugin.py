import asyncio
from collections import defaultdict
from contextlib import suppress
from typing import Any, ClassVar

from casona_plugin import Device, Done, Entity, Form, Hub, Plugin, PluginError, Problem, PublishError

from casona_mcp import radio
from casona_mcp.client import Client, address, probe


def form(key: str, **field: Any) -> dict[str, Any]:
    return {
        "type": "object",
        "properties": {key: {"type": "string", **field}},
        "required": [key],
        "additionalProperties": False,
    }


class Clock:
    def __init__(self, hub: Hub, entry: str, client: Client):
        self.hub = hub
        self.entry = entry
        self.client = client
        self.problem = Problem(hub, entry)
        self.lock = asyncio.Lock()
        self.task: asyncio.Task[None] | None = None
        self.saved: dict[str, str] = {}
        self.state: dict[str, Any] | None = None
        self.name = ""

    async def refresh(self, request: str | None = None, *, start: bool = False) -> None:
        saved = await radio.stations(self.client)
        state = await radio.status(self.client, saved)
        changed = list(saved.items()) != list(self.saved.items())
        if start or changed:
            entity = Entity("radio", "media_player", "Radio", sources=list(saved))
            device = Device(self.client.key, self.name, [entity], model="Neon Clock")
            await self.hub.publish_devices(self.entry, [device], request)
        elif state["status"] == "idle" and self.state and "source" in self.state:
            state["source"] = self.state["source"]
        if start or state != self.state:
            await self.hub.publish_state(self.entry, self.client.key, "radio", state, True, request)
        self.saved, self.state = saved, state
        await self.problem.clear()

    async def unavailable(self, error: PluginError) -> None:
        if error.code == "certificate_changed":
            await self.client.session.close()
        await self.problem.report("error", str(error), reason=error.reason, code=error.code)
        if self.state is not None:
            self.state = None
            try:
                await self.hub.publish_state(self.entry, self.client.key, "radio", None, False)
            except PublishError:
                await self.problem.report("warning", "Cannot publish clock state")

    async def poll(self) -> None:
        delay = 3
        while not self.client.session.closed:
            await asyncio.sleep(delay)
            async with self.lock:
                if self.client.session.closed:
                    return
                try:
                    await self.refresh()
                except PluginError as error:
                    await self.unavailable(error)
                    delay = min(60, delay * 2)
                except PublishError:
                    await self.problem.report("warning", "Cannot publish clock state")
                else:
                    delay = 3

    async def close(self) -> None:
        if self.task:
            self.task.cancel()
            with suppress(asyncio.CancelledError):
                await self.task
        async with self.lock:
            await self.client.session.close()


class McpPlugin(Plugin):
    manifest: ClassVar = {"version": "0.1.0", "setup": form("host", title="Clock IP", minLength=1, maxLength=15)}

    def __init__(self):
        self.clocks: dict[str, Clock] = {}
        self.locks = defaultdict(asyncio.Lock)

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Form | Done:
        host = address((context or data)["host"])
        if any(clock.client.host == host for clock in self.clocks.values()):
            raise PluginError("Remove the existing clock entry before pairing again")
        if context is None:
            fingerprint = await probe(host)
            return Form(form("confirm", const=fingerprint[:8]), {"host": host, "fingerprint": fingerprint})
        fingerprint = context["fingerprint"]
        if not context.get("confirmed"):
            if data.get("confirm") != fingerprint[:8]:
                raise PluginError("Different fingerprint")
            return Form(form("token", title="Agent token", writeOnly=True), {**context, "confirmed": True})
        credentials = {"host": host, "fingerprint": fingerprint, "token": data["token"]}
        client = Client(**credentials)
        async with client.session:
            name = await client.initialize()
            await radio.status(client, await radio.stations(client))
        return Done(name, credentials)

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        async with self.locks[entry]:
            if old := self.clocks.pop(entry, None):
                await old.close()
            clock = Clock(self.hub, entry, Client(**data))
            try:
                clock.name = await clock.client.initialize()
                await clock.refresh(request, start=True)
                clock.task = asyncio.create_task(clock.poll())
                self.clocks[entry] = clock
            finally:
                if not clock.task:
                    await clock.close()

    async def stop(self, entry: str) -> None:
        async with self.locks[entry]:
            if clock := self.clocks.pop(entry, None):
                await clock.close()

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        clock = self.clocks.get(entry)
        if not clock or device != clock.client.key or entity != "radio":
            raise PluginError("Unknown clock radio")
        try:
            async with asyncio.timeout(9), clock.lock:
                if clock.state is None or clock.client.session.closed:
                    raise PluginError("Clock unavailable")
                try:
                    await radio.control(clock.client, clock.saved, name, data)
                    await clock.refresh(request)
                except PluginError as error:
                    if error.code == "certificate_changed":
                        await clock.unavailable(error)
                    raise
        except TimeoutError as error:
            raise PluginError("Clock command timed out", "timeout") from error
