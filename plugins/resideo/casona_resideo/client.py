import time
from dataclasses import dataclass
from email.utils import parsedate_to_datetime
from typing import Any
from urllib.parse import quote, urlencode

import httpx

DEFAULT_API = "https://api.honeywellhome.com"
TIMEOUT = 8.0


def _retry_after(value: str | None) -> float:
    if not value:
        return 0
    if value.isascii() and value.isdecimal() and len(value) <= 10:
        return int(value)
    try:
        return max(0, parsedate_to_datetime(value).timestamp() - time.time())
    except ValueError, OverflowError, OSError:
        return 0


class ResideoError(Exception):
    def __init__(self, reason: str, status: int | None = None, retry_after: float = 0):
        super().__init__(reason)
        self.status = status
        self.retry_after = retry_after


class AuthError(ResideoError):
    pass


class Unreachable(ResideoError):
    pass


@dataclass
class Tokens:
    access: str
    refresh: str
    expires_at: float


class Client:
    def __init__(self, http: httpx.AsyncClient, api: str, key: str, secret: str):
        self.http = http
        self.api = api.rstrip("/")
        self.key = key
        self.secret = secret

    def authorize_url(self, callback: str) -> str:
        query = urlencode({"response_type": "code", "client_id": self.key, "redirect_uri": callback})
        return f"{self.api}/oauth2/authorize?{query}"

    async def exchange(self, code: str, callback: str) -> Tokens:
        return await self._token({"grant_type": "authorization_code", "code": code, "redirect_uri": callback})

    async def refresh(self, refresh_token: str) -> Tokens:
        return await self._token({"grant_type": "refresh_token", "refresh_token": refresh_token})

    async def locations(self, access: str) -> list[dict[str, Any]]:
        body = await self._send("GET", "/v2/locations", access)
        if not isinstance(body, list):
            raise ResideoError("unexpected locations reply")
        return [loc for loc in body if isinstance(loc, dict)]

    async def change(self, access: str, location: str, device: str, values: dict[str, Any]) -> None:
        await self._send(
            "POST",
            f"/v2/devices/thermostats/{quote(device, safe='')}",
            access,
            params={"locationId": location},
            json=values,
        )

    async def _token(self, form: dict[str, str]) -> Tokens:
        body = await self._request(
            "POST", "/oauth2/token", data=form, auth=httpx.BasicAuth(self.key, self.secret), auth_error=(400, 401)
        )
        try:
            return Tokens(
                access=str(body["access_token"]),
                refresh=str(body.get("refresh_token") or form.get("refresh_token") or ""),
                expires_at=time.time() + float(body.get("expires_in", 0)),
            )
        except KeyError, TypeError, ValueError:
            raise ResideoError("unexpected token reply") from None

    async def _send(self, method: str, path: str, access: str, **kwargs: Any) -> Any:
        params = {"apikey": self.key, **kwargs.pop("params", {})}
        headers = {"Authorization": f"Bearer {access}"}
        return await self._request(method, path, params=params, headers=headers, auth_error=(401,), **kwargs)

    async def _request(self, method: str, path: str, auth_error: tuple[int, ...], **kwargs: Any) -> Any:
        try:
            response = await self.http.request(method, self.api + path, timeout=TIMEOUT, **kwargs)
        except httpx.HTTPError as error:
            raise Unreachable(type(error).__name__) from None
        if response.status_code in auth_error:
            raise AuthError(f"HTTP {response.status_code}", response.status_code)
        if response.status_code >= 400:
            raise ResideoError(
                f"HTTP {response.status_code}", response.status_code, _retry_after(response.headers.get("Retry-After"))
            )
        if not response.content:
            return None
        try:
            return response.json()
        except ValueError:
            raise ResideoError("invalid JSON") from None
