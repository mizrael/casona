import asyncio
import hashlib

import pytest

from casona_tapo import rtsp


def md5(text):
    return hashlib.md5(text.encode()).hexdigest()


async def serve(user, password):
    async def handle(reader, writer):
        while True:
            try:
                head = (await reader.readuntil(b"\r\n\r\n")).decode()
            except asyncio.IncompleteReadError:
                break
            cseq = next(line.split(": ")[1] for line in head.split("\r\n") if line.startswith("CSeq"))
            uri = head.split(" ")[1]
            auth = next((line[15:] for line in head.split("\r\n") if line.startswith("Authorization:")), None)
            expected = md5(f"{md5(f'{user}:cam:{password}')}:n1:{md5(f'DESCRIBE:{uri}')}")
            if auth is not None and f'response="{expected}"' in auth:
                writer.write(f"RTSP/1.0 200 OK\r\nCSeq: {cseq}\r\nContent-Length: 3\r\n\r\nv=0".encode())
            else:
                writer.write(
                    f'RTSP/1.0 401 Unauthorized\r\nCSeq: {cseq}\r\nWWW-Authenticate: Digest realm="cam", nonce="n1"\r\n\r\n'.encode()
                )
            await writer.drain()
        writer.close()

    return await asyncio.start_server(handle, "127.0.0.1", 0)


@pytest.fixture
async def server(monkeypatch):
    server = await serve("cam user", "p@ss:word")
    monkeypatch.setattr(rtsp, "PORT", server.sockets[0].getsockname()[1])
    yield server
    server.close()


async def test_digest_login_succeeds_only_with_the_right_password(server):
    assert await rtsp.check("127.0.0.1", "cam user", "p@ss:word")
    assert not await rtsp.check("127.0.0.1", "cam user", "wrong")


def test_stream_url_encodes_credentials_and_brackets_ipv6():
    assert rtsp.stream_url("192.168.1.40", "a b", "p@ss:/x") == "rtsp://a%20b:p%40ss%3A%2Fx@192.168.1.40:554/stream1"
    assert rtsp.stream_url("fd00::1", "u", "p") == "rtsp://u:p@[fd00::1]:554/stream1"
