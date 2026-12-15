import asyncio
import hashlib
import json
import re
import ssl
from ipaddress import IPv4Address
from typing import Any

import aiohttp
from casona_plugin import PluginError

VERSION = "2025-06-18"
TOOLS = {"get_status", "list_stations", "play_radio", "stop_audio", "set_volume"}
CHANGED = "Certificate changed: set the device up again"
INVALID = "Invalid clock response"


def address(host: str) -> str:
    try:
        if str(IPv4Address(host)) == host:
            return host
    except ValueError:
        pass
    raise PluginError("Enter the clock IP address")


async def probe(host: str) -> str:
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    context.check_hostname = False
    context.verify_mode = ssl.CERT_NONE
    try:
        async with asyncio.timeout(6):
            _, writer = await asyncio.open_connection(address(host), 443, ssl=context)
            try:
                certificate = writer.get_extra_info("ssl_object").getpeercert(binary_form=True)
                return hashlib.sha256(certificate).hexdigest()
            finally:
                writer.close()
                await writer.wait_closed()
    except OSError as error:
        raise PluginError("Cannot reach clock", "connection_lost") from error


class Client:
    def __init__(self, host: str, fingerprint: str, token: str):
        self.host = address(host)
        if not re.fullmatch("[a-f0-9]{64}", fingerprint) or not re.fullmatch("[a-f0-9]{64}", token):
            raise PluginError("Invalid clock credentials", "wrong_credentials")
        self.key = fingerprint
        self.url = f"https://{self.host}/mcp"
        self.session = aiohttp.ClientSession(
            connector=aiohttp.TCPConnector(limit=1, ssl=aiohttp.Fingerprint(bytes.fromhex(fingerprint))),
            timeout=aiohttp.ClientTimeout(total=6),
            headers={
                "Authorization": f"Bearer {token}",
                "Accept": "application/json, text/event-stream",
                "MCP-Protocol-Version": VERSION,
            },
            trust_env=False,
        )
        self.sequence = 0

    async def rpc(self, method: str, params: dict[str, Any]) -> dict[str, Any]:
        self.sequence += 1
        request = {"jsonrpc": "2.0", "method": method, "params": params}
        notification = method == "notifications/initialized"
        if not notification:
            request["id"] = self.sequence
        try:
            async with self.session.post(self.url, json=request, allow_redirects=False) as response:
                if response.status in (401, 403):
                    raise PluginError("Clock refused the token", "wrong_credentials")
                if notification and response.status == 202:
                    return {}
                if response.status != 200 or notification:
                    raise PluginError("Clock refused the request")
                body = await response.json()
        except aiohttp.ServerFingerprintMismatch as error:
            raise PluginError(CHANGED, code="certificate_changed") from error
        except (aiohttp.ClientError, OSError) as error:
            raise PluginError("Cannot reach clock", "connection_lost") from error
        except ValueError as error:
            raise PluginError(INVALID) from error
        if not isinstance(body, dict) or body.get("jsonrpc") != "2.0" or body.get("id") != self.sequence:
            raise PluginError(INVALID)
        result = body.get("result")
        if "error" in body or not isinstance(result, dict) or result.get("isError"):
            raise PluginError("Clock could not complete the request")
        return result

    async def initialize(self) -> str:
        result = await self.rpc(
            "initialize",
            {"protocolVersion": VERSION, "capabilities": {}, "clientInfo": {"name": "Casona", "version": "1"}},
        )
        info = result.get("serverInfo")
        if result.get("protocolVersion") != VERSION or not isinstance(info, dict):
            raise PluginError("Unsupported MCP server", "unsupported")
        name = info.get("name")
        if not isinstance(name, str) or not name.strip() or len(name.encode()) > 256:
            raise PluginError(INVALID)
        await self.rpc("notifications/initialized", {})
        tools = (await self.rpc("tools/list", {})).get("tools")
        if not isinstance(tools, list) or not TOOLS.issubset(
            t["name"] for t in tools if isinstance(t, dict) and isinstance(t.get("name"), str)
        ):
            raise PluginError("Clock radio tools missing", "unsupported")
        return name

    async def call(self, name: str, **arguments: Any) -> Any:
        if name not in TOOLS:
            raise PluginError("Unsupported clock tool")
        result = await self.rpc("tools/call", {"name": name, "arguments": arguments})
        try:
            item = result["content"][0]
            if item["type"] != "text" or not isinstance(item["text"], str):
                raise PluginError(INVALID)
            if name in ("get_status", "list_stations"):
                return json.loads(item["text"])
        except (KeyError, IndexError, TypeError, ValueError) as error:
            raise PluginError(INVALID) from error
