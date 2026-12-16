import asyncio
import logging
import time
from pathlib import Path

import aiomqtt
from paho.mqtt.packettypes import PacketTypes
from paho.mqtt.properties import Properties

from casona_plugin.hub import Hub, encode

log = logging.getLogger("casona_plugin")


def _read(path: Path) -> str:
    try:
        return path.read_text().strip()
    except OSError:
        return ""


def sample(root: Path = Path("/sys/fs/cgroup"), membership: Path = Path("/proc/self/cgroup")) -> dict[str, int | float]:
    if _read(membership) != "0::/":
        return {}
    maximum = _read(root / "cpu.max")
    limit = _read(root / "memory.max")
    if not maximum and not limit:
        return {}
    result = {}
    for line in _read(root / "cpu.stat").splitlines():
        match line.split():
            case ["usage_usec", value] if value.isdecimal():
                result["usage"] = int(value)
    match maximum.split():
        case [quota, period] if quota.isdecimal() and period.isdecimal() and int(period):
            result["cpu_limit"] = int(quota) / int(period)
    for value, key in [(_read(root / "memory.current"), "memory_bytes"), (limit, "memory_limit")]:
        if value.isdecimal():
            result[key] = int(value)
    return result


async def report(client: aiomqtt.Client, hub: Hub) -> None:
    previous = (await asyncio.to_thread(sample)).get("usage")
    started = time.monotonic()
    hub.take_counters()
    properties = Properties(PacketTypes.PUBLISH)
    properties.MessageExpiryInterval = 30
    while True:
        await asyncio.sleep(30)
        data = await asyncio.to_thread(sample)
        now = time.monotonic()
        elapsed = now - started
        usage = data.pop("usage", None)
        if previous is not None and usage is not None and usage >= previous:
            data["cpu_cores"] = (usage - previous) / (elapsed * 1_000_000)
        previous, started = usage, now
        counters = hub.take_counters()
        payload = encode({**data, **counters, "interval_ms": round(elapsed * 1000)})
        if counters["peak"]:
            log.info("plugin=%s counters=%s", hub.plugin_id, counters)
        try:
            await client.publish(
                f"hub/plugins/{hub.plugin_id}/metrics", payload, qos=0, properties=properties, timeout=2
            )
        except aiomqtt.MqttError:
            log.warning("metrics publication skipped")
