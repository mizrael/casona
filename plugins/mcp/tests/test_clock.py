import json
import secrets
import ssl
import subprocess
from unittest.mock import AsyncMock

import pytest
from aiohttp import web
from aiohttp.test_utils import TestServer
from casona_plugin import Hub, PluginError, PublishError

from casona_mcp import client, radio
from casona_mcp.plugin import Clock, McpPlugin


def certificate(tmp_path):
    cert, key = tmp_path / "cert.pem", tmp_path / "key.pem"
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
            "-subj",
            "/CN=clock.local",
            "-keyout",
            key,
            "-out",
            cert,
        ],
        check=True,
        capture_output=True,
    )
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.load_cert_chain(cert, key)
    return tls


@pytest.fixture
def tls(tmp_path):
    return certificate(tmp_path)


@pytest.fixture
def replacement(tmp_path):
    return certificate(tmp_path)


@pytest.fixture
async def clock(tls, monkeypatch):
    calls = []
    token = secrets.token_hex(32)
    status = {"audio": {"source": "none"}, "volume": 4}
    stations = [{"index": 0, "name": "Jazz"}, {"index": 1, "name": "0"}]

    async def handle(request):
        body = await request.json()
        calls.append(body)
        if request.headers["Authorization"] != f"Bearer {token}":
            return web.Response(status=401)
        match body["method"]:
            case "initialize":
                result = {"protocolVersion": "2025-06-18", "serverInfo": {"name": "Bedside"}}
            case "notifications/initialized":
                assert "id" not in body
                return web.Response(status=202)
            case "tools/list":
                result = {"tools": [{"name": name} for name in [*client.TOOLS, "reboot"]]}
            case "tools/call":
                params = body["params"]
                args = params["arguments"]
                text = "OK"
                match params["name"]:
                    case "list_stations":
                        text = json.dumps(stations or None)
                    case "get_status":
                        text = json.dumps(status)
                    case "play_radio":
                        index = int(args.get("station", "1"))
                        status["audio"] = {"source": "radio", "station": stations[index]["name"]}
                    case "stop_audio":
                        status["audio"] = {"source": "none"}
                    case "set_volume":
                        status["volume"] = args["level"]
                    case _:
                        pytest.fail("unexpected tool")
                result = {"isError": False, "content": [{"type": "text", "text": text}]}
            case _:
                pytest.fail("unexpected method")
        return web.json_response({"jsonrpc": "2.0", "id": body["id"], "result": result})

    app = web.Application()
    app.router.add_post("/mcp", handle)
    server = TestServer(app, host="127.0.0.1")
    await server.start_server(ssl=tls)
    try:
        connect = client.asyncio.open_connection
        monkeypatch.setattr(
            client.asyncio, "open_connection", lambda host, port, **kw: connect(host, server.port, **kw)
        )
        original = client.Client.__init__

        def local(self, **credentials):
            original(self, **credentials)
            self.url = f"https://127.0.0.1:{server.port}/mcp"

        monkeypatch.setattr(client.Client, "__init__", local)
        yield token, calls, stations, status, server
    finally:
        await server.close()


async def test_pin_is_confirmed_before_credentials(clock):
    token, calls, _, _, _ = clock
    plugin = McpPlugin()
    first = await plugin.setup({"host": "127.0.0.1"}, None, "")
    assert not calls
    prefix = first.schema["properties"]["confirm"]["const"]
    with pytest.raises(PluginError, match="Different"):
        await plugin.setup({"confirm": "wrong"}, first.context, "")
    second = await plugin.setup({"confirm": prefix}, first.context, "")
    assert second.schema["properties"]["token"]["writeOnly"]
    changed = {**second.context, "fingerprint": prefix + "0" * 56}
    with pytest.raises(PluginError, match="Certificate changed"):
        await plugin.setup({"token": token}, changed, "")
    assert not calls
    with pytest.raises(PluginError, match="refused the token"):
        await plugin.setup({"token": secrets.token_hex(32)}, second.context, "")
    done = await plugin.setup({"token": token}, second.context, "")
    assert done.title == "Bedside"
    assert done.data["fingerprint"] == first.context["fingerprint"]


async def test_replaced_peer_receives_no_request_on_reconnect(clock, replacement):
    token, _, _, _, server = clock
    plugin = McpPlugin()
    publish = AsyncMock()
    Hub("mcp", plugin, publish)
    host = "127.0.0.1"
    pin = await client.probe(host)
    await plugin.start("entry", {"host": host, "fingerprint": pin, "token": token}, "start")
    handler = AsyncMock(return_value=web.Response(status=401))
    app = web.Application()
    app.router.add_post("/mcp", handler)
    other = TestServer(app, host=host, port=server.port)
    try:
        await server.close()
        await other.start_server(ssl=replacement)
        with pytest.raises(PluginError, match="Certificate changed"):
            await plugin.command("entry", pin, "radio", "play", {}, "cmd")
        handler.assert_not_awaited()
        assert plugin.clocks["entry"].client.session.closed
        assert not json.loads(publish.await_args.args[1])["available"]
        assert token not in str(publish.await_args_list)
    finally:
        await other.close()
        await plugin.stop("entry")


async def test_radio_snapshot_and_commands_use_the_existing_clock_protocol(clock):
    token, calls, stations, status, _ = clock
    plugin = McpPlugin()
    publish = AsyncMock()
    Hub("mcp", plugin, publish)
    host = "127.0.0.1"
    pin = await client.probe(host)
    await plugin.start("entry", {"host": host, "fingerprint": pin, "token": token}, "start")

    async def command(name, **data):
        await plugin.command("entry", pin, "radio", name, data, "cmd")

    def last():
        return json.loads(publish.await_args.args[1])

    try:
        device = json.loads(publish.await_args_list[0].args[1])["devices"][0]
        assert device["key"] == pin
        assert device["entities"][0]["sources"] == ["Jazz", "0"]
        assert last()["request"] == "start"
        assert last()["state"] == {"status": "idle", "volume": 40}
        await plugin.clocks["entry"].refresh()
        assert publish.await_count == 2
        await command("play", source="0")
        assert last()["state"]["source"] == "0"
        assert last()["request"] == "cmd"
        await command("stop")
        assert last()["state"] == {"status": "idle", "source": "0", "volume": 40}
        await command("play")
        assert last()["state"]["status"] == "playing"
        for percent, level in [(0, 1), (14, 1), (15, 2), (100, 10)]:
            await command("set_volume", volume=percent)
            assert last()["state"]["volume"] == level * 10
        stations.pop(0)
        stations[0]["index"] = 0
        with pytest.raises(PluginError, match="Station list changed"):
            await command("play", source="0")
        status["audio"] = {"source": "DLNA", "state": "playing"}
        await command("stop")
        assert status["audio"]["source"] == "DLNA"
        assert last()["state"]["status"] == "idle"
        assert "source" not in last()["state"]
        plays = [c["params"]["arguments"] for c in calls if c["params"].get("name") == "play_radio"]
        assert plays == [{"station": "1"}, {}]
        with pytest.raises(PluginError, match="Unknown radio command"):
            await command("reboot")
    finally:
        await plugin.stop("entry")


async def test_poll_recovers_after_bad_snapshot_and_failed_offline_publish(monkeypatch):
    peer = AsyncMock()
    peer.key = "clock"
    peer.session.closed = False
    peer.call.side_effect = [None, {}, None, {"audio": {"source": "none"}, "volume": 3}]
    hub = AsyncMock()
    hub.publish_state.side_effect = [PublishError(), None]
    clock = Clock(hub, "entry", peer)
    clock.state = {"status": "idle", "volume": 30}
    delays = []

    async def wait(seconds):
        delays.append(seconds)
        peer.session.closed = len(delays) == 3

    monkeypatch.setattr("casona_mcp.plugin.asyncio.sleep", wait)
    await clock.poll()
    assert 2.7 <= delays[0] <= 3
    assert 5.4 <= delays[1] <= 6
    assert delays[2:] == [3]
    offline, recovered = hub.publish_state.await_args_list
    assert offline.args[3:] == (None, False)
    assert recovered.args[3:] == ({"status": "idle", "volume": 30}, True, None)


async def test_no_stations_and_duplicate_names_are_not_guessed():
    fake = AsyncMock()
    fake.call.return_value = None
    assert await radio.stations(fake) == {}
    fake.call.return_value = [{"index": 0, "name": "Jazz"}, {"index": 1, "name": "Jazz"}]
    saved = await radio.stations(fake)
    await radio.control(fake, saved, "play", {"source": "Jazz (2)"})
    fake.call.assert_awaited_with("play_radio", station="1")
    fake.call.return_value = {"audio": {"source": "radio", "station": "Jazz"}, "volume": 1}
    assert await radio.status(fake, saved) == {"status": "playing", "volume": 10}
