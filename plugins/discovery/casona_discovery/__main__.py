import asyncio
import json
import logging
import os
import socket
import time
import uuid
from collections import OrderedDict
from pathlib import Path
from typing import Any

import aiomqtt
from kasa import Discover
from zeroconf import IPVersion, ServiceStateChange
from zeroconf.asyncio import AsyncServiceBrowser, AsyncServiceInfo, AsyncZeroconf

from casona_discovery.candidates import PROBE, from_esphome, from_onvif, from_tplink

log = logging.getLogger("casona_discovery")

TOPIC = "hub/discovery/found"
ESPHOME = "_esphomelib._tcp.local."
WSD = ("239.255.255.250", 3702)
SCAN_EVERY = 300.0
EXPIRE_AFTER = 3 * SCAN_EVERY
LISTEN_FOR = 5.0
MAX_KNOWN = 256
MAX_RESOLVING = 32
MAX_DATAGRAM = 16 * 1024
MAX_BACKOFF = 30.0


Key = tuple[str, str]


class Announcer:
    def __init__(self) -> None:
        self.queue: asyncio.Queue[dict[str, str]] = asyncio.Queue(maxsize=MAX_KNOWN)
        self.known: OrderedDict[Key, tuple[dict[str, str], float]] = OrderedDict()
        self.live: dict[str, Key] = {}

    def found(self, candidate: dict[str, str] | None) -> Key | None:
        if candidate is None:
            return None
        key = (candidate["source"], candidate["id"])
        previous = self.known.get(key)
        self.known[key] = (candidate, time.monotonic())
        self.known.move_to_end(key)
        while len(self.known) > MAX_KNOWN:
            self.known.popitem(last=False)
        if previous is None or previous[0] != candidate:
            self._put(candidate)
        return key

    def repeat(self) -> None:
        current = set(self.live.values())
        cutoff = time.monotonic() - EXPIRE_AFTER
        for key, (candidate, seen) in list(self.known.items()):
            if key in current or seen >= cutoff:
                self._put(candidate)
            else:
                del self.known[key]

    def _put(self, candidate: dict[str, str]) -> None:
        try:
            self.queue.put_nowait(candidate)
        except asyncio.QueueFull:
            log.warning("announcement queue full, dropping")


async def publish(announcer: Announcer) -> None:
    host = os.environ.get("CASONA_MQTT_HOST", "127.0.0.1")
    port = int(os.environ.get("CASONA_MQTT_PORT", "1884"))
    password = Path(os.environ.get("CASONA_MQTT_PASSWORD_FILE", "/run/secrets/mqtt_password")).read_text().strip()
    backoff = 1.0
    while True:
        try:
            async with aiomqtt.Client(
                host,
                port,
                username="discovery",
                password=password,
                identifier="discovery",
                protocol=aiomqtt.ProtocolVersion.V5,
            ) as client:
                log.info("connected to the broker")
                backoff = 1.0
                announcer.repeat()
                while True:
                    candidate = await announcer.queue.get()
                    await client.publish(TOPIC, json.dumps(candidate, separators=(",", ":")).encode(), qos=1)
        except aiomqtt.MqttError as error:
            log.warning("mqtt connection lost (%s), reconnecting in %.0fs", error, backoff)
        await asyncio.sleep(backoff)
        backoff = min(backoff * 2, MAX_BACKOFF)


async def mdns(announcer: Announcer) -> None:
    zc = AsyncZeroconf(ip_version=IPVersion.V4Only)
    resolving: set[asyncio.Task[None]] = set()

    async def resolve(service_type: str, name: str) -> None:
        info = AsyncServiceInfo(service_type, name)
        if await info.async_request(zc.zeroconf, 3000):
            key = announcer.found(from_esphome(name, info.parsed_addresses(IPVersion.V4Only), info.properties))
            if key is not None and (name in announcer.live or len(announcer.live) < MAX_KNOWN):
                announcer.live[name] = key

    def changed(zeroconf: Any, service_type: str, name: str, state_change: ServiceStateChange) -> None:
        if state_change is ServiceStateChange.Removed:
            announcer.live.pop(name, None)
            return
        if len(resolving) >= MAX_RESOLVING:
            return
        task = asyncio.create_task(resolve(service_type, name))
        resolving.add(task)
        task.add_done_callback(resolving.discard)

    browser = AsyncServiceBrowser(zc.zeroconf, [ESPHOME], handlers=[changed])
    try:
        await asyncio.Event().wait()
    finally:
        await browser.async_cancel()
        await zc.async_close()


class _Probe(asyncio.DatagramProtocol):
    def __init__(self, announcer: Announcer) -> None:
        self.announcer = announcer

    def datagram_received(self, data: bytes, addr: tuple[str | Any, int]) -> None:
        if len(data) <= MAX_DATAGRAM:
            self.announcer.found(from_onvif(addr[0], data))


async def onvif(announcer: Announcer) -> None:
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 1)
    sock.bind(("0.0.0.0", 0))
    transport, _ = await asyncio.get_running_loop().create_datagram_endpoint(lambda: _Probe(announcer), sock=sock)
    try:
        transport.sendto(PROBE.format(id=uuid.uuid4()).encode(), WSD)
        await asyncio.sleep(LISTEN_FOR)
    finally:
        transport.close()


async def tplink(announcer: Announcer) -> None:
    def raw(found: Any) -> None:
        meta = found["meta"]
        announcer.found(from_tplink(meta["ip"], meta["port"], found["discovery_response"]))

    await Discover.discover(on_discovered_raw=raw, discovery_timeout=int(LISTEN_FOR))


async def scan(announcer: Announcer) -> None:
    while True:
        results = await asyncio.gather(onvif(announcer), tplink(announcer), return_exceptions=True)
        for result in results:
            if isinstance(result, Exception):
                log.warning("scan failed (%s)", type(result).__name__)
        announcer.repeat()
        await asyncio.sleep(SCAN_EVERY)


async def run() -> None:
    announcer = Announcer()
    await asyncio.gather(publish(announcer), mdns(announcer), scan(announcer))


def main() -> None:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(levelname)s %(name)s: %(message)s")
    logging.getLogger("kasa").setLevel(logging.WARNING)
    asyncio.run(run())


if __name__ == "__main__":
    main()
