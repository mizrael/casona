import asyncio
import contextlib
import hashlib
import re
import secrets

from casona_tapo.rtsp import bracket

PORT = 8800
TIMEOUT = 10.0
MAX_HEADER = 8192
HASH = re.compile(r"[0-9A-F]{64}")

_PARAM = re.compile(r'(\w+)="?([^",]*)"?')


def password_hash(password: str) -> str:
    return hashlib.sha256(password.encode()).hexdigest().upper()


def stream_url(host: str, digest: str, child: str | None = None) -> str:
    tail = f"?deviceId={child}" if child else ""
    return f"tapo://admin:{digest}@{bracket(host)}/{tail}"


def _md5(text: str) -> str:
    return hashlib.md5(text.encode()).hexdigest()


def authorization(challenge: str, digest: str, cnonce: str) -> str | None:
    scheme, _, rest = challenge.partition(" ")
    if scheme.lower() != "digest":
        return None
    params = {k.lower(): v for k, v in _PARAM.findall(rest)}
    realm, nonce, qop = params.get("realm"), params.get("nonce"), params.get("qop")
    if realm is None or nonce is None:
        return None
    ha1 = _md5(f"admin:{realm}:{digest}")
    ha2 = _md5("POST:/stream")
    response = _md5(f"{ha1}:{nonce}:00000001:{cnonce}:{qop}:{ha2}") if qop else _md5(f"{ha1}:{nonce}:{ha2}")
    header = f'Digest username="admin", realm="{realm}", nonce="{nonce}", uri="/stream", response="{response}"'
    if qop:
        header += f', qop={qop}, nc=00000001, cnonce="{cnonce}"'
    if opaque := params.get("opaque"):
        header += f', opaque="{opaque}", algorithm=MD5'
    return header


def _request(host: str, auth: str | None) -> bytes:
    lines = [
        "POST /stream HTTP/1.1",
        f"Host: {bracket(host)}:{PORT}",
        "Content-Type: multipart/mixed; boundary=--client-stream-boundary--",
        "Content-Length: 0",
    ]
    if auth:
        lines.append(f"Authorization: {auth}")
    return ("\r\n".join(lines) + "\r\n\r\n").encode()


async def _exchange(writer: asyncio.StreamWriter, reader: asyncio.StreamReader, payload: bytes) -> tuple[int, str]:
    writer.write(payload)
    await writer.drain()
    head = await reader.readuntil(b"\r\n\r\n")
    if len(head) > MAX_HEADER:
        raise ConnectionError("header too large")
    lines = head.decode("latin-1").split("\r\n")
    status = int(lines[0].split(" ")[1])
    challenge = next(
        (v.strip() for k, _, v in (l.partition(":") for l in lines[1:]) if k.lower() == "www-authenticate"), ""
    )
    return status, challenge


async def check(host: str, digest: str) -> bool:
    async with asyncio.timeout(TIMEOUT):
        reader, writer = await asyncio.open_connection(host, PORT, limit=MAX_HEADER)
        try:
            status, challenge = await _exchange(writer, reader, _request(host, None))
            if status != 401:
                raise ConnectionError(f"unexpected status {status}")
            auth = authorization(challenge, digest, secrets.token_hex(16))
            if auth is None:
                raise ConnectionError("unsupported challenge")
            status, _ = await _exchange(writer, reader, _request(host, auth))
        finally:
            writer.close()
            with contextlib.suppress(Exception):
                await writer.wait_closed()
    return status == 200
