import asyncio

import pytest

from casona_tapo import direct


async def serve(digest):
    seen = []

    async def handle(reader, writer):
        while True:
            try:
                head = (await reader.readuntil(b"\r\n\r\n")).decode()
            except asyncio.IncompleteReadError:
                break
            auth = next(
                (line.split(": ", 1)[1] for line in head.split("\r\n") if line.startswith("Authorization:")), None
            )
            seen.append(auth)
            if auth is None:
                challenge = 'Digest realm="TP-Link IP-Camera",algorithm="MD5",encrypt_type="3",qop="auth",nonce="n1",opaque="o1"'
                writer.write(f"HTTP/1.0 401 Unauthorized\r\nWWW-Authenticate: {challenge}\r\n\r\n".encode())
            else:
                cnonce = auth.split('cnonce="')[1].split('"')[0]
                good = direct.authorization(
                    'Digest realm="TP-Link IP-Camera",qop="auth",nonce="n1",opaque="o1"', digest, cnonce
                )
                writer.write(b"HTTP/1.0 200 OK\r\n\r\n" if auth == good else b"HTTP/1.0 401 Unauthorized\r\n\r\n")
            await writer.drain()
        writer.close()

    server = await asyncio.start_server(handle, "127.0.0.1", 0)
    return server, server.sockets[0].getsockname()[1], seen


@pytest.mark.parametrize("password,ok", [("right", True), ("wrong", False)])
async def test_check_signs_in_with_the_hash_on_one_connection(monkeypatch, password, ok):
    server, port, seen = await serve(direct.password_hash("right"))
    monkeypatch.setattr(direct, "PORT", port)
    async with server:
        assert await direct.check("127.0.0.1", direct.password_hash(password)) is ok
    assert seen[0] is None and 'username="admin"' in seen[1] and "qop=auth" in seen[1]
    assert password not in seen[1]


def test_stream_url_shape():
    digest = direct.password_hash("pw")
    assert direct.HASH.fullmatch(digest)
    assert direct.stream_url("fd00::5", digest) == f"tapo://admin:{digest}@[fd00::5]/"
    assert direct.stream_url("10.0.0.5", digest, "AB") == f"tapo://admin:{digest}@10.0.0.5/?deviceId=AB"
