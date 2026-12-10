import math
import re
from typing import Any

from aioesphomeapi import (
    BinarySensorInfo,
    BinarySensorState,
    ButtonInfo,
    DeviceInfo,
    EntityInfo,
    EntityState,
    EventInfo,
    LightInfo,
    LightState,
    SensorInfo,
    SensorState,
    SwitchInfo,
    SwitchState,
)
from aioesphomeapi.object_id import compute_object_id
from casona_plugin import Device, Entity

KINDS: dict[type[EntityInfo], str] = {
    SensorInfo: "sensor",
    BinarySensorInfo: "binary",
    SwitchInfo: "switch",
    LightInfo: "switch",
    ButtonInfo: "button",
}
DOMAINS: dict[type[EntityInfo], str] = {
    SensorInfo: "sensor",
    BinarySensorInfo: "binary_sensor",
    SwitchInfo: "switch",
    LightInfo: "light",
    ButtonInfo: "button",
    EventInfo: "event",
}


def sanitize_key(value: str) -> str:
    return re.sub(r"[^a-z0-9_]", "_", value.lower())[:64] or "entity"


def base_key(info: EntityInfo) -> str:
    return sanitize_key(info.object_id or compute_object_id(info.name))


def _with_suffix(key: str, suffix: str) -> str:
    return key[: 64 - len(suffix)] + suffix


def entity_keys(infos: list[EntityInfo]) -> dict[tuple[int, int], str]:
    supported = sorted((i for i in infos if type(i) in DOMAINS), key=lambda i: (i.device_id, DOMAINS[type(i)], i.key))
    bases = [base_key(i) for i in supported]
    keys: dict[tuple[int, int], str] = {}
    used: set[str] = set()
    for info, base in zip(supported, bases, strict=True):
        key = base
        if bases.count(base) > 1:
            suffix = f"_{DOMAINS[type(info)]}" + (f"_{info.device_id}" if info.device_id else "")
            key = _with_suffix(base, suffix)
        if key in used:
            key = _with_suffix(key, f"_{info.key}")
        used.add(key)
        keys[(info.device_id, info.key)] = key
    return keys


def device_key(mac_address: str) -> str:
    return re.sub(r"[^0-9a-f]", "", mac_address.lower())


def to_entity(info: EntityInfo, key: str) -> Entity | None:
    kind = KINDS.get(type(info))
    if kind is None:
        return None
    unit = (info.unit_of_measurement or None) if isinstance(info, SensorInfo) else None
    return Entity(key=key, kind=kind, name=info.name, unit=unit)


def to_device(info: DeviceInfo, entities: list[Entity]) -> Device:
    return Device(
        key=device_key(info.mac_address),
        name=info.friendly_name or info.name,
        model=info.model or None,
        manufacturer=info.manufacturer or "Espressif",
        entities=entities,
    )


def to_value(state: EntityState) -> Any:
    match state:
        case SensorState():
            return None if state.missing_state or not math.isfinite(state.state) else state.state
        case BinarySensorState() | SwitchState():
            return None if state.missing_state else state.state
        case LightState():
            return state.state
    return None
