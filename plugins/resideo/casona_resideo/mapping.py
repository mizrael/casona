import math
from typing import Any

from casona_plugin import Device, Entity, PluginError

MODES = {"off": ("Off",), "heat": ("Heat", "EmergencyHeat"), "cool": ("Cool",), "auto": ("Auto",)}
FROM_VENDOR = {"Off": "off", "Heat": "heat", "EmergencyHeat": "heat", "Cool": "cool", "Auto": "auto"}
USES = {"off": (), "heat": ("heat",), "cool": ("cool",), "auto": ("heat", "cool")}


def thermostats(locations: list[dict[str, Any]]) -> dict[str, tuple[str, dict[str, Any]]]:
    found: dict[str, tuple[str, dict[str, Any]]] = {}
    for location in locations:
        location_id = str(location.get("locationID", ""))
        for device in location.get("devices") or []:
            if isinstance(device, dict) and device.get("deviceClass") == "Thermostat" and device.get("deviceID"):
                found[str(device["deviceID"])] = (location_id, device)
    return found


def unit(device: dict[str, Any]) -> str:
    return "°F" if device.get("units") == "Fahrenheit" else "°C"


def _number(value: Any) -> float | None:
    return float(value) if isinstance(value, int | float) and math.isfinite(value) else None


def _vendor(device: dict[str, Any], mode: str) -> str | None:
    allowed = device.get("allowedModes") or []
    return next((v for v in MODES[mode] if v in allowed), None)


def modes(device: dict[str, Any]) -> list[str] | None:
    allowed = device.get("allowedModes")
    if not isinstance(allowed, list) or not allowed:
        return None
    return [mode for mode in MODES if _vendor(device, mode) is not None] or None


def to_device(key: str, device: dict[str, Any]) -> Device:
    name = str(device.get("userDefinedDeviceName") or device.get("name") or key)[:64]
    u = unit(device)
    entities = [
        Entity("thermostat", "thermostat", name, modes=modes(device)),
        Entity("temperature", "sensor", "Temperature", u),
    ]
    if _number(device.get("indoorHumidity")) is not None:
        entities.append(Entity("humidity", "sensor", "Humidity", "%"))
    model = device.get("deviceModel")
    return Device(key, name, entities, model=str(model)[:64] if model else None, manufacturer="Resideo")


def states(device: dict[str, Any]) -> dict[str, Any]:
    values = device.get("changeableValues") or {}
    mode = FROM_VENDOR.get(values.get("mode"), "off")
    thermostat: dict[str, Any] = {
        "current": _number(device.get("indoorTemperature")),
        "mode": mode,
        "unit": unit(device),
    }
    for which in USES[mode]:
        setpoint = _number(values.get(f"{which}Setpoint"))
        if setpoint is not None:
            thermostat[f"{which}_setpoint"] = setpoint
    return {
        "thermostat": thermostat,
        "temperature": _number(device.get("indoorTemperature")),
        "humidity": _number(device.get("indoorHumidity")),
    }


def available(device: dict[str, Any]) -> bool:
    return device.get("isAlive") is not False


def _step(device: dict[str, Any]) -> float:
    return 1.0 if unit(device) == "°F" else 0.5


def setpoints_change(device: dict[str, Any], data: dict[str, Any]) -> dict[str, Any]:
    values = dict(device.get("changeableValues") or {})
    allowed = set(device.get("allowedModes") or [])
    can = {"heat": bool(allowed & {"Heat", "EmergencyHeat", "Auto"}), "cool": bool(allowed & {"Cool", "Auto"})}
    given = {k: data[k] for k in ("heat", "cool") if data.get(k) is not None}
    if not given:
        raise PluginError("No setpoint given", reason="unsupported", code="no_setpoint")
    for which, value in given.items():
        value = _number(value)
        if value is None:
            raise PluginError(f"Invalid {which} setpoint", reason="unsupported", code="invalid_setpoint")
        if not can[which]:
            raise PluginError(f"This thermostat cannot {which}", reason="unsupported", code=f"{which}_not_supported")
        low = _number(device.get(f"min{which.capitalize()}Setpoint"))
        high = _number(device.get(f"max{which.capitalize()}Setpoint"))
        if (low is not None and value < low) or (high is not None and value > high):
            raise PluginError(
                f"{which.capitalize()} setpoint out of range",
                reason="unsupported",
                code="setpoint_out_of_range",
                details={"min": low, "max": high},
            )
        if value % _step(device):
            raise PluginError(
                f"{which.capitalize()} setpoint must be a multiple of {_step(device):g}",
                reason="unsupported",
                code="setpoint_step",
                details={"step": _step(device)},
            )
        values[f"{which}Setpoint"] = value
    heat, cool = _number(values.get("heatSetpoint")), _number(values.get("coolSetpoint"))
    if values.get("mode") == "Auto" and heat is not None and cool is not None and heat > cool:
        raise PluginError("Heat setpoint above cool setpoint", reason="unsupported", code="setpoints_crossed")
    if values.get("thermostatSetpointStatus") == "NoHold":
        values["thermostatSetpointStatus"] = "TemporaryHold"
    return values


def mode_change(device: dict[str, Any], mode: Any) -> dict[str, Any]:
    if not isinstance(mode, str) or mode not in MODES:
        raise PluginError("Unknown mode", reason="unsupported", code="unknown_mode")
    vendor = _vendor(device, mode)
    if vendor is None:
        raise PluginError(
            f"This thermostat cannot use mode {mode}",
            reason="unsupported",
            code="mode_not_supported",
            details={"supported": [str(m) for m in device.get("allowedModes") or []]},
        )
    values = dict(device.get("changeableValues") or {})
    values["mode"] = vendor
    return values
