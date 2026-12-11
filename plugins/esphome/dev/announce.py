import asyncio
import socket
import sys

from zeroconf import IPVersion
from zeroconf.asyncio import AsyncServiceInfo, AsyncZeroconf


async def main(name: str, friendly_name: str, mac: str) -> None:
    probe = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    probe.connect(("10.255.255.255", 1))
    address = probe.getsockname()[0]
    probe.close()
    info = AsyncServiceInfo(
        "_esphomelib._tcp.local.",
        f"{name}._esphomelib._tcp.local.",
        addresses=[socket.inet_aton(address)],
        port=6053,
        properties={"mac": mac.replace(":", "").lower(), "friendly_name": friendly_name, "platform": "host"},
        server=f"{name}.local.",
    )
    zc = AsyncZeroconf(ip_version=IPVersion.V4Only)
    await zc.async_register_service(info)
    await asyncio.Event().wait()


asyncio.run(main(*sys.argv[1:4]))
