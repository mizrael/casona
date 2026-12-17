import base64
import hashlib
import html
import json
import re
import secrets
import time
from collections.abc import Callable
from dataclasses import dataclass
from email.utils import parsedate_to_datetime
from typing import Any
from urllib.parse import parse_qs, quote, urlencode, urljoin, urlparse

import httpx

LOGIN = "https://login.resideo.com"
API = "https://api.ha.resideo.com"
CLIENT_ID = "SRmiA7CaYi1JgivDZdzzoZu4X5VBogGt"
CALLBACK_PATH = "/ios/com.resideo.firstalert/callback"
AUDIENCE = "https://resideo-prod.auth0.com/api/v2/"
SCOPE = "openid profile email offline_access"
SIGN_UP = "https://myid.resideo.com/sign-up?userType=consumer"
TENANT = "resideo-prod"
CONNECTION = "Username-Password-Authentication"
AUTH0_APP = (
    "eyJ2ZXJzaW9uIjoiMS4xNC4wIiwibmFtZSI6ImF1dGgwLWZsdXR0ZXIiLCJlbnYiOnsiY29yZSI6"
    "IjIuMTAuMCIsImlPUyI6IjI2LjEiLCJzd2lmdCI6IjUueCJ9fQ"
)
AUTH0_WEB = "eyJuYW1lIjoiYXV0aDAuanMtdWxwIiwidmVyc2lvbiI6IjkuMTMuMiJ9"
WEB_AGENT = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X)"
APP_AGENT = "First Alert/2440 CFNetwork/3860.600.12 Darwin/25.5.0"
APIM_KEY = "b60885e8a9b44680a29ea1f03452878a"
CHANNEL = "ds-notification-service"
THERMOSTATS = "/ris-public-api/api/{version}/devices/thermostats/{mac}"
TIMEOUT = 10.0
PASTE_MAX = 4096

CREDENTIALS = {"invalid_user_password", "invalid_grant", "invalid_credentials"}
LOCKED = {"too_many_attempts", "blocked_user"}
PIECE = re.compile(r"[^\s'\"\u201c\u201d\u2018\u2019<>]+")
FIELD = re.compile(r'name="(wresult|wctx)"\s+value="([^"]*)"')


def _retry_after(value: str | None) -> float:
    if not value:
        return 0
    if value.isascii() and value.isdecimal() and len(value) <= 10:
        return int(value)
    try:
        return max(0, parsedate_to_datetime(value).timestamp() - time.time())
    except ValueError, OverflowError, OSError:
        return 0


def _b64url(raw: bytes) -> str:
    return base64.urlsafe_b64encode(raw).decode("ascii").rstrip("=")


class ResideoError(Exception):
    def __init__(self, reason: str, status: int | None = None, retry_after: float = 0):
        super().__init__(reason)
        self.status = status
        self.retry_after = retry_after


class AuthError(ResideoError):
    pass


class SignInError(ResideoError):
    pass


class Unreachable(ResideoError):
    pass


@dataclass
class Tokens:
    access: str
    refresh: str
    expires_at: float
    lifetime: float


@dataclass
class Authorize:
    url: str
    verifier: str
    state: str


def _auth0_code(response: httpx.Response) -> str | None:
    try:
        body = response.json()
    except ValueError:
        body = None
    code = None
    if isinstance(body, dict):
        raw = body.get("code") or body.get("error") or body.get("name")
        code = str(raw) if raw else None
    if code is None and "Wrong email or password" in response.text:
        code = "invalid_user_password"
    if code in CREDENTIALS:
        return "credentials"
    if code == "invalid_captcha":
        return "captcha"
    if code in LOCKED:
        return "locked"
    return code


def _query(location: str) -> dict[str, list[str]]:
    return parse_qs(urlparse(location).query)


def _one(query: dict[str, list[str]], key: str) -> str | None:
    values = query.get(key)
    return values[0] if values and len(values) == 1 and values[0] else None


class Client:
    def __init__(self, http: httpx.AsyncClient, session: Callable[[], httpx.AsyncClient], login: str, api: str):
        self.http = http
        self.session = session
        self.login = login.rstrip("/")
        self.api = api.rstrip("/")
        self.callback = self.login + CALLBACK_PATH

    def _authorize_query(self, challenge: str, state: str) -> str:
        return urlencode(
            {
                "state": state,
                "scope": SCOPE,
                "signUpUrl": SIGN_UP,
                "client_id": CLIENT_ID,
                "code_challenge_method": "S256",
                "response_type": "code",
                "max_age": "0",
                "audience": AUDIENCE,
                "redirect_uri": self.callback,
                "code_challenge": challenge,
                "prompt": "login",
                "auth0Client": AUTH0_APP,
            }
        )

    def authorize(self) -> Authorize:
        verifier = _b64url(secrets.token_bytes(32))
        challenge = _b64url(hashlib.sha256(verifier.encode("ascii")).digest())
        state = _b64url(secrets.token_bytes(32))
        return Authorize(f"{self.login}/authorize?{self._authorize_query(challenge, state)}", verifier, state)

    def code_from(self, pasted: str, state: str) -> str:
        if len(pasted) > PASTE_MAX:
            raise SignInError("paste")
        for piece in PIECE.findall(pasted):
            url = urlparse(piece)
            if f"{url.scheme}://{url.netloc}{url.path}" != self.callback:
                continue
            query = parse_qs(url.query)
            if _one(query, "error"):
                raise SignInError("refused")
            code, returned = _one(query, "code"), _one(query, "state")
            if not code or not returned:
                raise SignInError("paste")
            if not secrets.compare_digest(returned, state):
                raise SignInError("state")
            return code
        raise SignInError("paste")

    async def exchange(self, code: str, verifier: str) -> Tokens:
        return await self._token(
            {
                "client_id": CLIENT_ID,
                "code": code,
                "redirect_uri": self.callback,
                "code_verifier": verifier,
                "grant_type": "authorization_code",
            },
            {"Auth0-Client": AUTH0_APP},
        )

    async def refresh(self, refresh_token: str) -> Tokens:
        return await self._token(
            {"grant_type": "refresh_token", "refresh_token": refresh_token, "client_id": CLIENT_ID}
        )

    async def sign_in(self, email: str, password: str) -> Tokens:
        start = self.authorize()
        try:
            async with self.session() as web:
                code = await self._sign_in(web, start, email, password)
        except httpx.HTTPError as error:
            raise Unreachable(type(error).__name__) from None
        return await self.exchange(code, start.verifier)

    async def _sign_in(self, web: httpx.AsyncClient, start: Authorize, email: str, password: str) -> str:
        headers = {"User-Agent": WEB_AGENT}
        first = await web.get(start.url, headers=headers, timeout=TIMEOUT)
        auth0_state = _one(_query(first.headers.get("Location", "")), "state")
        if first.status_code != 302 or not auth0_state:
            raise self._flow(first)
        page = await web.get(f"{self.login}/login", params={"state": auth0_state}, headers=headers, timeout=TIMEOUT)
        csrf = web.cookies.get("_csrf")
        if page.status_code != 200 or not csrf:
            raise self._flow(page)
        login = await web.post(
            f"{self.login}/usernamepassword/login",
            json={
                "client_id": CLIENT_ID,
                "redirect_uri": self.callback,
                "tenant": TENANT,
                "response_type": "code",
                "scope": SCOPE,
                "audience": AUDIENCE,
                "_csrf": csrf,
                "state": auth0_state,
                "_intstate": "deprecated",
                "username": email,
                "password": password,
                "connection": CONNECTION,
            },
            headers={**headers, "Auth0-Client": AUTH0_WEB, "Origin": self.login},
            timeout=TIMEOUT,
        )
        refused = _auth0_code(login)
        if refused in ("credentials", "captcha", "locked"):
            raise SignInError(refused, login.status_code)
        fields = {name: html.unescape(value) for name, value in FIELD.findall(login.text)}
        if login.status_code != 200 or not fields.get("wresult"):
            raise self._flow(login)
        form = {"wa": "wsignin1.0", "wresult": fields["wresult"]}
        if fields.get("wctx"):
            form["wctx"] = fields["wctx"]
        back = await web.post(
            f"{self.login}/login/callback", data=form, headers={**headers, "Origin": self.login}, timeout=TIMEOUT
        )
        resume = urljoin(self.login + "/", back.headers.get("Location", ""))
        if back.status_code != 302 or not resume.startswith(self.login + "/authorize/resume?"):
            raise self._flow(back)
        last = await web.get(resume, headers=headers, timeout=TIMEOUT)
        location = last.headers.get("Location", "")
        query = _query(location)
        if last.status_code != 302 or not location.startswith(self.callback + "?"):
            raise self._flow(last)
        code, state = _one(query, "code"), _one(query, "state")
        if not code or not state or not secrets.compare_digest(state, start.state):
            raise SignInError("flow", last.status_code)
        return code

    @staticmethod
    def _flow(response: httpx.Response) -> ResideoError:
        if response.status_code == 429 or response.status_code >= 500:
            return ResideoError(
                f"HTTP {response.status_code}",
                response.status_code,
                _retry_after(response.headers.get("Retry-After")),
            )
        return SignInError("flow", response.status_code)

    async def _token(self, body: dict[str, str], headers: dict[str, str] | None = None) -> Tokens:
        try:
            response = await self.http.post(
                f"{self.login}/oauth/token",
                json=body,
                headers={"User-Agent": WEB_AGENT, **(headers or {})},
                timeout=TIMEOUT,
            )
        except httpx.HTTPError as error:
            raise Unreachable(type(error).__name__) from None
        if response.status_code in (400, 401, 403):
            raise AuthError(f"HTTP {response.status_code}", response.status_code)
        if response.status_code >= 300:
            raise self._flow(response)
        try:
            data = response.json()
            lifetime = float(data.get("expires_in", 0))
            return Tokens(
                access=str(data["access_token"]),
                refresh=str(data.get("refresh_token") or body.get("refresh_token") or ""),
                expires_at=time.time() + lifetime,
                lifetime=lifetime,
            )
        except KeyError, TypeError, ValueError:
            raise ResideoError("unexpected token reply") from None

    async def accounts(self, access: str) -> dict[str, Any]:
        body = await self._send("GET", "/ris-public-api/api/v1/accounts", access)
        if not isinstance(body, dict):
            raise ResideoError("unexpected accounts reply")
        return body

    async def shadow(self, access: str, mac: str) -> dict[str, Any]:
        return self._reported(await self._send("GET", self._thermostat("v2", mac), access))

    async def configuration(self, access: str, mac: str) -> dict[str, Any]:
        return self._reported(await self._send("GET", self._thermostat("v2", mac) + "/configuration", access))

    async def change(self, access: str, mac: str, command: str, body: dict[str, Any]) -> None:
        await self._send("PUT", f"{self._thermostat('v1', mac)}/{command}", access, json={**body, "ChannelId": CHANNEL})

    @staticmethod
    def _thermostat(version: str, mac: str) -> str:
        return THERMOSTATS.format(version=version, mac=quote(mac, safe=""))

    @staticmethod
    def _reported(body: Any) -> dict[str, Any]:
        reported = body.get("Reported") if isinstance(body, dict) else None
        if not isinstance(reported, dict):
            raise ResideoError("unexpected device reply")
        return reported

    async def _send(self, method: str, path: str, access: str, **kwargs: Any) -> Any:
        headers = {
            "Authorization": f"Bearer {access}",
            "Accept": "application/json",
            "Ocp-Apim-Subscription-Key": APIM_KEY,
            "User-Agent": APP_AGENT,
        }
        try:
            response = await self.http.request(method, self.api + path, headers=headers, timeout=TIMEOUT, **kwargs)
        except httpx.HTTPError as error:
            raise Unreachable(type(error).__name__) from None
        if response.status_code == 401:
            raise AuthError("HTTP 401", 401)
        if response.status_code >= 400:
            raise ResideoError(
                f"HTTP {response.status_code}", response.status_code, _retry_after(response.headers.get("Retry-After"))
            )
        if not response.content:
            return None
        try:
            return json.loads(response.content)
        except ValueError:
            raise ResideoError("invalid JSON") from None
