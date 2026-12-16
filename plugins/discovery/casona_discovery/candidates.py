import re
from typing import Any
from urllib.parse import unquote

from defusedxml import ElementTree

MAX_TEXT = 64
_ID = re.compile(r"[^A-Za-z0-9:_.-]")
_CONTROL = re.compile(r"[\x00-\x1f\x7f-\x9f]")


def clean(value: Any) -> str | None:
    if not isinstance(value, str):
        return None
    value = _CONTROL.sub("", value).strip()[:MAX_TEXT].strip()
    return value or None


def ident(value: Any) -> str | None:
    if not isinstance(value, str):
        return None
    value = _ID.sub("", value)[:MAX_TEXT]
    return value or None


def candidate(source: str, address: str, name: Any, uid: Any, **extra: Any) -> dict[str, str] | None:
    name, uid = clean(name), ident(uid)
    if name is None or uid is None:
        return None
    result = {"source": source, "address": address, "name": name, "id": uid}
    for key, value in extra.items():
        value = clean(value)
        if value is not None:
            result[key] = value
    return result


def _text(value: bytes | None) -> str | None:
    return value.decode("utf-8", "replace") if value else None


def from_esphome(name: str, addresses: list[str], properties: dict[bytes, bytes | None]) -> dict[str, str] | None:
    if not addresses:
        return None
    label = _text(properties.get(b"friendly_name")) or name.split(".", 1)[0]
    return candidate("esphome", addresses[0], label, _text(properties.get(b"mac")))


PROBE = (
    '<?xml version="1.0" encoding="UTF-8"?>'
    '<e:Envelope xmlns:e="http://www.w3.org/2003/05/soap-envelope" '
    'xmlns:w="http://schemas.xmlsoap.org/ws/2004/08/addressing" '
    'xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery" '
    'xmlns:dn="http://www.onvif.org/ver10/network/wsdl">'
    "<e:Header><w:MessageID>uuid:{id}</w:MessageID>"
    '<w:To e:mustUnderstand="true">urn:schemas-xmlsoap-org:ws:2005:04:discovery</w:To>'
    '<w:Action e:mustUnderstand="true">http://schemas.xmlsoap.org/ws/2005/04/discovery/Probe</w:Action>'
    "</e:Header><e:Body><d:Probe><d:Types>dn:NetworkVideoTransmitter</d:Types></d:Probe></e:Body></e:Envelope>"
)


def _local(tag: str) -> str:
    return tag.rsplit("}", 1)[-1]


def from_onvif(address: str, payload: bytes) -> dict[str, str] | None:
    try:
        root = ElementTree.fromstring(payload)
    except Exception:  # noqa: BLE001
        return None
    match = next((e for e in root.iter() if _local(e.tag) == "ProbeMatch"), None)
    if match is None:
        return None
    fields = {_local(e.tag): (e.text or "").strip() for e in match.iter()}
    scopes: dict[str, str] = {}
    for scope in fields.get("Scopes", "").split():
        prefix = "onvif://www.onvif.org/"
        if scope.startswith(prefix) and "/" in scope[len(prefix) :]:
            key, value = scope[len(prefix) :].split("/", 1)
            scopes.setdefault(key.lower(), unquote(value))
    model = scopes.get("hardware")
    return candidate(
        "onvif",
        address,
        scopes.get("name") or model,
        fields.get("Address"),
        model=model,
        vendor=scopes.get("mfr") or scopes.get("manufacturer"),
    )


TAPO_TYPES = ("SMART.IPCAMERA", "SMART.TAPOPLUG", "SMART.TAPOHUB")


def from_tplink(address: str, port: int, response: dict[str, Any]) -> dict[str, str] | None:
    if port == 9999:
        system = response.get("system")
        result = system.get("get_sysinfo") if isinstance(system, dict) else None
        if not isinstance(result, dict) or result.get("mic_type", result.get("type")) != "IOT.SMARTPLUGSWITCH":
            return None
        model = result.get("model")
        if not isinstance(model, str) or model.partition("(")[0] not in ("HS103", "HS220"):
            return None
        return candidate(
            "tplink", address, model, result.get("mac") or result.get("mic_mac"), model=model, vendor="TP-Link"
        )
    result = response.get("result")
    if not isinstance(result, dict):
        return None
    model = result.get("device_model")
    kind = result.get("device_type")
    if kind not in TAPO_TYPES and not (
        kind == "SMART.KASASWITCH" and isinstance(model, str) and model.partition("(")[0] == "HS220"
    ):
        return None
    return candidate("tplink", address, model, result.get("mac"), model=model, vendor="TP-Link")
