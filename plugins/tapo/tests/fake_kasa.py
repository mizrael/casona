import copy
import json
from pathlib import Path
from typing import Any

from kasa import Credentials, DeviceConfig, SmartProtocol
from kasa.exceptions import AuthenticationError, SmartErrorCode
from kasa.smart import SmartDevice
from kasa.transports.basetransport import BaseTransport

FIXTURES = Path(__file__).parent / "fixtures"
HUB_CHILDREN = {"T310": "aa01", "T110": "aa02", "T100": "aa03", "S200B": "aa04"}


def fixture(name: str) -> dict[str, Any]:
    return json.loads((FIXTURES / f"{name}.json").read_text())


def hub_fixture(children: dict[str, str] = HUB_CHILDREN) -> dict[str, Any]:
    info = fixture("H100")
    infos, components, devices = [], [], {}
    for model, device_id in children.items():
        child = fixture(model)
        child_info = {**child["get_device_info"], "device_id": device_id, "nickname": ""}
        infos.append(child_info)
        components.append({"device_id": device_id, "component_list": child["component_nego"]["component_list"]})
        devices[device_id] = {**child, "get_device_info": child_info}
    info["get_child_device_list"] = {"child_device_list": infos, "start_index": 0, "sum": len(infos)}
    info["get_child_device_component_list"] = {
        "child_component_list": components,
        "start_index": 0,
        "sum": len(components),
    }
    info["child_devices"] = devices
    return info


class FakeTransport(BaseTransport):
    def __init__(self, info: dict[str, Any], config: DeviceConfig):
        super().__init__(config=config)
        self.info = info
        self.down = False
        self.refuse = False
        self.calls: list[str] = []

    @property
    def default_port(self) -> int:
        return 80

    @property
    def credentials_hash(self) -> str | None:
        return "aGFzaA=="

    async def send(self, request: str) -> dict[str, Any]:
        if self.refuse:
            raise AuthenticationError("refused")
        if self.down:
            raise TimeoutError
        return self.handle(self.info, json.loads(request))

    def child(self, device_id: str) -> dict[str, Any]:
        return self.info["child_devices"][device_id]

    def handle(self, info: dict[str, Any], request: dict[str, Any]) -> dict[str, Any]:
        method, params = request["method"], request.get("params") or {}
        self.calls.append(method)
        if method == "multipleRequest":
            responses = [{"method": r["method"], **self.handle(info, r)} for r in params["requests"]]
            return {"error_code": 0, "result": {"responses": responses}}
        if method == "control_child":
            inner = self.handle(self.child(params["device_id"]), params["requestData"])
            return {"error_code": 0, "result": {"responseData": inner}}
        if method == "set_device_info":
            info["get_device_info"].update(params)
            for child in info.get("get_child_device_list", {}).get("child_device_list", []):
                if child["device_id"] == info["get_device_info"].get("device_id"):
                    child.update(params)
            return {"error_code": 0, "result": {}}
        if method.startswith("set_") or method in ("play_alarm", "stop_alarm"):
            if method == "play_alarm":
                info.setdefault("get_device_info", {})["in_alarm"] = True
            if method == "stop_alarm":
                info.setdefault("get_device_info", {})["in_alarm"] = False
            return {"error_code": 0, "result": {}}
        if method in info:
            return {"error_code": 0, "result": copy.deepcopy(info[method])}
        return {"error_code": SmartErrorCode.UNKNOWN_METHOD_ERROR.value}

    async def close(self) -> None:
        pass

    async def reset(self) -> None:
        pass


def device(
    info: dict[str, Any], host: str = "10.0.0.5", transport: FakeTransport | None = None
) -> tuple[SmartDevice, FakeTransport]:
    config = DeviceConfig(host, credentials=Credentials("user@example.com", "pw"))
    transport = transport or FakeTransport(info, config)
    return SmartDevice(host, config=config, protocol=SmartProtocol(transport=transport)), transport
