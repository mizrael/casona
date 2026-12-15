from typing import Any

from casona_plugin import PluginError

from casona_mcp.client import INVALID, Client


async def stations(client: Client) -> dict[str, str]:
    rows = await client.call("list_stations")
    if rows is None:
        return {}
    if not isinstance(rows, list) or len(rows) > 8:
        raise PluginError(INVALID)
    saved = {}
    for index, row in enumerate(rows):
        if not isinstance(row, dict) or type(row.get("index")) is not int or row["index"] != index:
            raise PluginError(INVALID)
        name = row.get("name")
        if not isinstance(name, str) or not name.strip() or len(name.encode()) >= 48:
            raise PluginError(INVALID)
        label = name
        suffix = 2
        while label in saved:
            label = f"{name} ({suffix})"
            suffix += 1
        saved[label] = name
    return saved


async def status(client: Client, saved: dict[str, str]) -> dict[str, Any]:
    result = await client.call("get_status")
    if not isinstance(result, dict) or not isinstance(result.get("audio"), dict):
        raise PluginError(INVALID)
    volume = result.get("volume")
    audio = result["audio"]
    if type(volume) is not int or not 1 <= volume <= 10 or audio.get("source") not in ("none", "radio", "DLNA", "URL"):
        raise PluginError(INVALID)
    playing = audio["source"] == "radio"
    state = {"status": "playing" if playing else "idle", "volume": volume * 10}
    if playing:
        matches = [label for label, name in saved.items() if name == audio.get("station")]
        if len(matches) == 1:
            state["source"] = matches[0]
    return state


async def control(client: Client, saved: dict[str, str], name: str, data: dict[str, Any]) -> None:
    if name == "play":
        if "source" not in data:
            await client.call("play_radio")
            return
        source = data["source"]
        current = await stations(client)
        if source not in saved or list(saved.items()) != list(current.items()):
            raise PluginError("Station list changed")
        await client.call("play_radio", station=str(list(current).index(source)))
    elif name == "stop":
        if (await status(client, saved))["status"] == "playing":
            await client.call("stop_audio")
    elif name == "set_volume":
        volume = data.get("volume")
        if type(volume) is not int or not 0 <= volume <= 100:
            raise PluginError("Invalid volume")
        await client.call("set_volume", level=max(1, (volume + 5) // 10))
    else:
        raise PluginError("Unknown radio command")
