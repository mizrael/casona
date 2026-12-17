import base64
import binascii
import math
from typing import Any

from casona_plugin import Device, Entity, PluginError

MODES = {"off": ("Off",), "heat": ("Heat", "EmergencyHeat"), "cool": ("Cool",), "auto": ("Auto",)}
FROM_VENDOR = {"Off": "off", "Heat": "heat", "EmergencyHeat": "heat", "Cool": "cool", "Auto": "auto"}
USES = {"off": (), "heat": ("heat",), "cool": ("cool",), "auto": ("heat", "cool")}
HOLDS = ("NoHold", "TemporaryHold")


def _list(value: Any) -> list[Any]:
    return value if isinstance(value, list) else []


def _dict(value: Any) -> dict[str, Any]:
    return value if isinstance(value, dict) else {}


def _kind(global_id: Any) -> str:
    if not isinstance(global_id, str):
        return ""
    try:
        decoded = base64.b64decode(global_id + "=" * (-len(global_id) % 4)).decode("utf-8", "ignore")
    except ValueError, binascii.Error:
        return ""
    return decoded.split(":", 1)[0]


def _is_thermostat(device: dict[str, Any]) -> bool:
    kind = _kind(device.get("id")).lower()
    model = str(device.get("globalDeviceType") or "").lower()
    return "thermostat" in kind or "thermostat" in model or "lyric" in model


def thermostats(accounts: dict[str, Any]) -> tuple[dict[str, dict[str, str]], list[str]]:
    found: dict[str, dict[str, str]] = {}
    places: list[str] = []
    for user in _list(_dict(accounts.get("data")).get("consumerUsers")):
        for location in _list(_dict(_dict(user).get("consumerAccount")).get("locations")):
            location = _dict(location)
            if isinstance(location.get("name"), str) and location["name"]:
                places.append(location["name"])
            for entry in _list(location.get("consumerDevices")):
                entry = _dict(entry)
                device = _dict(entry.get("device"))
                mac = device.get("deviceId")
                if isinstance(mac, str) and mac and _is_thermostat(device):
                    found[mac] = {
                        "name": str(entry.get("name") or mac)[:64],
                        "model": str(device.get("globalDeviceType") or "")[:64],
                    }
    return found, places


def _number(value: Any) -> float | None:
    return (
        float(value)
        if isinstance(value, int | float) and not isinstance(value, bool) and math.isfinite(value)
        else None
    )


def celsius(config: dict[str, Any]) -> bool:
    return config.get("TemperatureUnits") == "C"


def unit(config: dict[str, Any]) -> str:
    return "°C" if celsius(config) else "°F"


def _shown(config: dict[str, Any], fahrenheit: float | None, step: float) -> float | None:
    if fahrenheit is None or not celsius(config):
        return fahrenheit
    return round(round((fahrenheit - 32) / 1.8 / step) * step, 1)


def _wire(config: dict[str, Any], value: float) -> int:
    return math.floor((value * 1.8 + 32 if celsius(config) else value) + 0.5)


def _step(config: dict[str, Any]) -> float:
    return 0.5 if celsius(config) else 1.0


def _vendor(config: dict[str, Any], mode: str) -> str | None:
    allowed = _list(config.get("SystemSwitchCapabilities"))
    return next((v for v in MODES[mode] if v in allowed), None)


def modes(config: dict[str, Any]) -> list[str] | None:
    return [mode for mode in MODES if _vendor(config, mode) is not None] or None


def to_device(mac: str, info: dict[str, str], config: dict[str, Any], shadow: dict[str, Any]) -> Device:
    name = info["name"]
    entities = [
        Entity("thermostat", "thermostat", name, modes=modes(config)),
        Entity("temperature", "sensor", "Temperature", unit(config)),
    ]
    if _number(shadow.get("DisplayedIndoorHumidity")) is not None:
        entities.append(Entity("humidity", "sensor", "Humidity", "%"))
    return Device(mac, name, entities, model=info["model"] or None, manufacturer="Resideo")


def _mode(shadow: dict[str, Any]) -> str:
    return FROM_VENDOR.get(shadow.get("SystemSwitch"), "off")


def states(config: dict[str, Any], shadow: dict[str, Any]) -> dict[str, Any]:
    mode = _mode(shadow)
    current = _shown(config, _number(shadow.get("DisplayedIndoorTemperature")), 0.1)
    setpoint = _dict(shadow.get("Setpoint"))
    thermostat: dict[str, Any] = {"current": current, "mode": mode, "unit": unit(config)}
    for which in USES[mode]:
        value = _shown(config, _number(setpoint.get(f"{which.capitalize()}Setpoint")), _step(config))
        if value is not None:
            thermostat[f"{which}_setpoint"] = value
    return {
        "thermostat": thermostat,
        "temperature": current,
        "humidity": _number(shadow.get("DisplayedIndoorHumidity")),
    }


def available(shadow: dict[str, Any]) -> bool:
    return shadow.get("Online") is not False


def _hold(shadow: dict[str, Any]) -> str:
    status = _dict(shadow.get("Setpoint")).get("SetpointStatus")
    return "TemporaryHold" if shadow.get("ScheduleEnabled") is True and status in HOLDS else "PermanentHold"


def setpoint_changes(config: dict[str, Any], shadow: dict[str, Any], data: dict[str, Any]) -> dict[str, int]:
    allowed = set(_list(config.get("SystemSwitchCapabilities")))
    can = {"heat": bool(allowed & {"Heat", "EmergencyHeat", "Auto"}), "cool": bool(allowed & {"Cool", "Auto"})}
    given = {k: data[k] for k in ("heat", "cool") if data.get(k) is not None}
    if not given:
        raise PluginError("No setpoint given", reason="unsupported", code="no_setpoint")
    setpoint = _dict(shadow.get("Setpoint"))
    wire: dict[str, int] = {}
    for which, value in given.items():
        value = _number(value)
        if value is None:
            raise PluginError(f"Invalid {which} setpoint", reason="unsupported", code="invalid_setpoint")
        if not can[which]:
            raise PluginError(f"This thermostat cannot {which}", reason="unsupported", code=f"{which}_not_supported")
        if value % _step(config):
            raise PluginError(
                f"{which.capitalize()} setpoint must be a multiple of {_step(config):g}",
                reason="unsupported",
                code="setpoint_step",
                details={"step": _step(config)},
            )
        low = _number(config.get(f"Minimum{which.capitalize()}SetpointAllowed"))
        high = _number(config.get(f"Maximum{which.capitalize()}SetpointAllowed"))
        current = _number(setpoint.get(f"{which.capitalize()}Setpoint"))
        shown = _shown(config, current, _step(config))
        sent = _wire(config, value)
        if current is not None and shown is not None and sent == current and value != shown:
            sent += 1 if value > shown else -1
        if (low is not None and sent < low) or (high is not None and sent > high):
            raise PluginError(
                f"{which.capitalize()} setpoint out of range",
                reason="unsupported",
                code="setpoint_out_of_range",
                details={"min": _shown(config, low, _step(config)), "max": _shown(config, high, _step(config))},
            )
        wire[which] = sent
    heat = wire.get("heat", _number(setpoint.get("HeatSetpoint")))
    cool = wire.get("cool", _number(setpoint.get("CoolSetpoint")))
    if shadow.get("SystemSwitch") == "Auto" and heat is not None and cool is not None and heat > cool:
        raise PluginError("Heat setpoint above cool setpoint", reason="unsupported", code="setpoints_crossed")
    return wire


def setpoint_commands(shadow: dict[str, Any], wire: dict[str, int]) -> list[tuple[str, dict[str, Any]]]:
    status = _hold(shadow)
    return [
        (f"{which}Setpoint", {"SetpointStatus": status, "SetpointValue": wire[which]})
        for which in ("cool", "heat")
        if which in wire
    ]


def mode_command(config: dict[str, Any], mode: Any) -> tuple[str, dict[str, Any]]:
    if not isinstance(mode, str) or mode not in MODES:
        raise PluginError("Unknown mode", reason="unsupported", code="unknown_mode")
    vendor = _vendor(config, mode)
    if vendor is None:
        raise PluginError(
            f"This thermostat cannot use mode {mode}",
            reason="unsupported",
            code="mode_not_supported",
            details={"supported": [str(m) for m in _list(config.get("SystemSwitchCapabilities"))]},
        )
    return "systemSwitch", {"SystemSwitchValue": vendor}


def applied(shadow: dict[str, Any], command: str, body: dict[str, Any]) -> dict[str, Any]:
    if command == "systemSwitch":
        return {**shadow, "SystemSwitch": body["SystemSwitchValue"]}
    key = "HeatSetpoint" if command == "heatSetpoint" else "CoolSetpoint"
    setpoint = {**_dict(shadow.get("Setpoint")), key: body["SetpointValue"], "SetpointStatus": body["SetpointStatus"]}
    return {**shadow, "Setpoint": setpoint}
