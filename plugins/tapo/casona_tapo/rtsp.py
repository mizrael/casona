import asyncio
import base64
import hashlib
import re
from urllib.parse import quote

PORT = 554
PATH = "/stream1"
MAX_HEADER = 8192

_PARAM = re.compile(r'(\w+)="?([^",]*)"?')


class RtspError(Exception):
    pass


def bracket(host: str) -> str:
    return f"[{host}]" if ":" in host else host


def stream_url(host: str, username: str, password: str) -> str:
    return f"rtsp://{quote(username, safe='')}:{quote(password, safe='')}@{bracket(host)}:{PORT}{PATH}"


def _md5(text: str) -> str:
    return hashlib.md5(text.encode()).hexdigest()


def authorization(challenge: str, uri: str, username: str, password: str) -> str | None:
    scheme, _, rest = challenge.partition(" ")
    if scheme.lower() == "basic":
        return "Basic " + base64.b64encode(f"{username}:{password}".encode()).decode()
    if scheme.lower() != "digest":
        return None
    params = {k.lower(): v for k, v in _PARAM.findall(rest)}
    realm, nonce = params.get("realm"), params.get("nonce")
    if realm is None or nonce is None:
        return None
    response = _md5(f"{_md5(f'{username}:{realm}:{password}')}:{nonce}:{_md5(f'DESCRIBE:{uri}')}")
    return f'Digest username="{username}", realm="{realm}", nonce="{nonce}", uri="{uri}", response="{response}"'


async def _response(reader: asyncio.StreamReader) -> tuple[int, dict[str, str]]:
    head = await reader.readuntil(b"\r\n\r\n")
    if len(head) > MAX_HEADER:
        raise RtspError("header too large")
    lines = head.decode("latin-1").split("\r\n")
    parts = lines[0].split(" ", 2)
    if len(parts) < 2 or not parts[0].startswith("RTSP/") or not parts[1].isdigit():
        raise RtspError("not an RTSP response")
    headers = {}
    for line in lines[1:]:
        name, sep, value = line.partition(":")
        if sep:
            headers.setdefault(name.strip().lower(), value.strip())
    length = int(headers.get("content-length", "0") or 0)
    if 0 < length <= MAX_HEADER:
        await reader.readexactly(length)
    return int(parts[1]), headers


async def check(host: str, username: str, password: str, timeout: float = 10.0) -> bool:
    uri = f"rtsp://{bracket(host)}:{PORT}{PATH}"
    async with asyncio.timeout(timeout):
        reader, writer = await asyncio.open_connection(host, PORT, limit=MAX_HEADER * 2)
        try:
            auth = None
            for cseq in (1, 2):
                request = f"DESCRIBE {uri} RTSP/1.0\r\nCSeq: {cseq}\r\nAccept: application/sdp\r\n"
                if auth is not None:
                    request += f"Authorization: {auth}\r\n"
                writer.write((request + "\r\n").encode())
                await writer.drain()
                status, headers = await _response(reader)
                if status == 200:
                    return True
                if status != 401 or auth is not None:
                    return False
                auth = authorization(headers.get("www-authenticate", ""), uri, username, password)
                if auth is None:
                    return False
            return False
        finally:
            writer.close()
