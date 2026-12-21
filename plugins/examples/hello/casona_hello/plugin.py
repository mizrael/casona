from typing import Any, ClassVar

from casona_plugin import Device, Done, Entity, Plugin, PluginError

MANIFEST = {
    "version": "0.1.0",
    "author": "Casona",
    "license": "Apache-2.0",
    "homepage": "https://github.com/mizrael/casona/tree/main/plugins/examples/hello",
    "setup": {
        "type": "object",
        "properties": {"name": {"type": "string", "title": "Name", "minLength": 1, "maxLength": 32}},
        "required": ["name"],
        "additionalProperties": False,
    },
    "events": {
        "toggled": {
            "type": "object",
            "properties": {"on": {"type": "boolean"}},
            "required": ["on"],
            "additionalProperties": False,
        }
    },
}


class HelloPlugin(Plugin):
    manifest: ClassVar[dict[str, Any]] = MANIFEST

    def __init__(self) -> None:
        self.switches: dict[str, bool] = {}

    async def setup(self, data: dict[str, Any], context: Any, callback: str) -> Done:
        name = str(data.get("name", "")).strip()
        if not name:
            raise PluginError("Name is required")
        return Done(title=name, data={"name": name})

    async def start(self, entry: str, data: dict[str, Any], request: str) -> None:
        on = self.switches.setdefault(entry, False)
        device = Device("switch", f"Hello {data['name']}", [Entity("power", "switch", "Power")], model="Hello World")
        await self.hub.publish_devices(entry, [device], request)
        await self.hub.publish_state(entry, "switch", "power", on, True, request)

    async def stop(self, entry: str) -> None:
        self.switches.pop(entry, None)

    async def command(
        self, entry: str, device: str, entity: str, name: str, data: dict[str, Any], request: str
    ) -> None:
        if entry not in self.switches or (device, entity) != ("switch", "power"):
            raise PluginError("Unknown device")
        if name not in ("turn_on", "turn_off"):
            raise PluginError("Unknown command")
        on = name == "turn_on"
        self.switches[entry] = on
        await self.hub.publish_state(entry, device, entity, on, True, request)
        await self.hub.fire(entry, "toggled", {"on": on}, device=device, entity=entity)
