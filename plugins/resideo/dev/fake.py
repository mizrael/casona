import base64
import hashlib
import html
import json
import os
import secrets
import ssl
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlencode, urlparse

EMAIL = os.environ.get("FAKE_EMAIL", "fake@example.com")
PASSWORD = os.environ.get("FAKE_PASSWORD", "fake-password")
CAPTCHA_EMAIL = "captcha@example.com"
ACCESS_TTL = int(os.environ.get("FAKE_ACCESS_TTL", "60"))
CALLBACK = "/ios/com.resideo.firstalert/callback"
MAC = "00005E005301"

pending: dict[str, dict] = {}
codes: dict[str, dict] = {}
tokens = {"refresh": None, "access": None, "expires": 0.0, "refreshes": 0}
puts: list[dict] = []
config = {
    "SystemSwitchCapabilities": ["Heat", "Off", "Cool", "Auto"],
    "MinimumHeatSetpointAllowed": 40.0,
    "MaximumHeatSetpointAllowed": 90.0,
    "MinimumCoolSetpointAllowed": 50.0,
    "MaximumCoolSetpointAllowed": 99.0,
    "TemperatureUnits": "C",
}
shadow = {
    "DeviceName": "Hall",
    "SystemSwitch": "Heat",
    "Setpoint": {"SetpointStatus": "NoHold", "HeatSetpoint": 70.0, "CoolSetpoint": 77.0},
    "DisplayedIndoorTemperature": 69.0,
    "DisplayedIndoorHumidity": 41,
    "ScheduleEnabled": True,
    "Online": True,
}
accounts = {
    "data": {
        "consumerUsers": [
            {
                "consumerAccount": {
                    "locations": [
                        {
                            "id": "L1",
                            "name": "Home",
                            "consumerDevices": [
                                {
                                    "name": "Hall",
                                    "device": {
                                        "deviceId": MAC,
                                        "globalDeviceType": "T10",
                                        "id": base64.b64encode(f"LyricThermostatDevice:{MAC}".encode()).decode(),
                                    },
                                }
                            ],
                        }
                    ]
                }
            }
        ]
    }
}
PAGE = """<!doctype html><title>Fake Resideo sign-in</title>
<form method="post" action="/_form?state={state}">
<p>Email <input name="email" value="{email}"></p><p>Password <input name="password" type="password"></p>
<p><button>Sign in</button></p></form>"""


def issue() -> dict:
    tokens.update(refresh=secrets.token_urlsafe(16), access=secrets.token_urlsafe(16), expires=time.time() + ACCESS_TTL)
    return {"access_token": tokens["access"], "refresh_token": tokens["refresh"], "expires_in": ACCESS_TTL}


def challenge(verifier: str) -> str:
    return base64.urlsafe_b64encode(hashlib.sha256(verifier.encode()).digest()).decode().rstrip("=")


class Handler(BaseHTTPRequestHandler):
    def reply(self, status: int, body=None, headers=None, kind="application/json"):
        data = b"" if body is None else (body if isinstance(body, bytes) else json.dumps(body).encode())
        self.send_response(status)
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def page(self, status: int, text: str, headers=None):
        self.reply(status, text.encode(), headers, "text/html")

    def base(self) -> str:
        return f"https://{self.headers.get('Host', 'fake-resideo')}"

    def finish_login(self, state: str) -> str:
        request = pending.pop(state)
        code = secrets.token_urlsafe(12)
        codes[code] = request
        return f"{request['redirect']}?{urlencode({'code': code, 'state': request['state']})}"

    def credentials(self, email: str, password: str):
        if email == CAPTCHA_EMAIL:
            return 400, {"code": "invalid_captcha", "description": "Invalid captcha value"}
        if (email, password) != (EMAIL, PASSWORD):
            return 401, {"code": "invalid_user_password", "description": "Wrong email or password."}
        return None

    def api(self) -> bool:
        bearer = self.headers.get("Authorization", "") == f"Bearer {tokens['access']}"
        ok = bearer and time.time() < tokens["expires"] and self.headers.get("Ocp-Apim-Subscription-Key")
        if not ok:
            self.reply(401, {"statusCode": 401, "message": "Unauthorized"})
        return bool(ok)

    def do_GET(self):
        url = urlparse(self.path)
        query = {k: v[0] for k, v in parse_qs(url.query).items()}
        if url.path == "/authorize":
            if query.get("redirect_uri") != self.base() + CALLBACK or query.get("code_challenge_method") != "S256":
                return self.reply(302, None, {"Location": "/auth-error"})
            state = secrets.token_urlsafe(12)
            pending[state] = {
                "state": query.get("state", ""),
                "challenge": query.get("code_challenge", ""),
                "redirect": query["redirect_uri"],
            }
            return self.reply(302, None, {"Location": f"/login?state={state}"})
        if url.path == "/login":
            if query.get("state") not in pending:
                return self.page(400, "unknown state")
            csrf = secrets.token_urlsafe(8)
            pending[query["state"]]["csrf"] = csrf
            text = PAGE.format(state=html.escape(query["state"]), email=html.escape(EMAIL))
            return self.page(200, text, {"Set-Cookie": f"_csrf={csrf}; Path=/; Secure; HttpOnly"})
        if url.path == "/authorize/resume":
            if query.get("state") not in pending or not pending[query["state"]].get("signed_in"):
                return self.page(400, "not signed in")
            return self.reply(302, None, {"Location": self.finish_login(query["state"])})
        if url.path == CALLBACK:
            return self.page(404, "<h1>Not found</h1>")
        if url.path == "/ris-public-api/api/v1/accounts":
            return self.api() and self.reply(200, accounts)
        if url.path == f"/ris-public-api/api/v2/devices/thermostats/{MAC}":
            return self.api() and self.reply(200, {"DeviceId": MAC, "Reported": shadow})
        if url.path == f"/ris-public-api/api/v2/devices/thermostats/{MAC}/configuration":
            return self.api() and self.reply(200, {"DeviceId": MAC, "Reported": config})
        if url.path == "/_log":
            return self.reply(200, {"puts": puts, "refreshes": tokens["refreshes"], "shadow": shadow})
        self.reply(404)

    def do_POST(self):
        url = urlparse(self.path)
        query = {k: v[0] for k, v in parse_qs(url.query).items()}
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if url.path == "/usernamepassword/login":
            data = json.loads(body)
            request = pending.get(data.get("state"))
            cookie = f"_csrf={request.get('csrf')}" if request else None
            if not request or data.get("_csrf") != request.get("csrf") or cookie not in self.headers.get("Cookie", ""):
                return self.reply(403, {"code": "invalid_request"})
            refused = self.credentials(data.get("username"), data.get("password"))
            if refused:
                return self.reply(*refused)
            request["signed_in"] = True
            wresult = html.escape(f"ok:{data['state']}")
            return self.page(200, f'<form><input name="wresult" value="{wresult}"><input name="wctx" value="x"></form>')
        if url.path == "/login/callback":
            form = {k: v[0] for k, v in parse_qs(body.decode()).items()}
            state = form.get("wresult", "").removeprefix("ok:")
            if form.get("wa") != "wsignin1.0" or state not in pending:
                return self.page(400, "bad callback")
            return self.reply(302, None, {"Location": f"/authorize/resume?state={state}"})
        if url.path == "/_form":
            form = {k: v[0] for k, v in parse_qs(body.decode()).items()}
            if query.get("state") not in pending or self.credentials(form.get("email"), form.get("password")):
                return self.page(401, "Wrong email or password. <a href='javascript:history.back()'>Back</a>")
            return self.reply(302, None, {"Location": self.finish_login(query["state"])})
        if url.path == "/oauth/token":
            data = json.loads(body)
            grant = data.get("grant_type")
            if grant == "authorization_code":
                request = codes.pop(data.get("code", ""), None)
                if (
                    not request
                    or request["redirect"] != data.get("redirect_uri")
                    or challenge(data.get("code_verifier", "")) != request["challenge"]
                ):
                    return self.reply(403, {"error": "invalid_grant"})
                return self.reply(200, issue())
            if grant == "refresh_token" and tokens["refresh"] and data.get("refresh_token") == tokens["refresh"]:
                tokens["refreshes"] += 1
                return self.reply(200, issue())
            return self.reply(403, {"error": "invalid_grant", "error_description": "Unknown or invalid refresh token."})
        self.reply(404)

    def do_PUT(self):
        url = urlparse(self.path)
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        prefix = f"/ris-public-api/api/v1/devices/thermostats/{MAC}/"
        if not url.path.startswith(prefix):
            return self.reply(404)
        if not self.api():
            return None
        command = url.path.removeprefix(prefix)
        if body.pop("ChannelId", None) != "ds-notification-service":
            return self.reply(400, {"message": "ChannelId required"})
        if command == "systemSwitch" and body.get("SystemSwitchValue") in config["SystemSwitchCapabilities"]:
            shadow["SystemSwitch"] = body["SystemSwitchValue"]
        elif command in ("heatSetpoint", "coolSetpoint") and isinstance(body.get("SetpointValue"), int):
            key = "HeatSetpoint" if command == "heatSetpoint" else "CoolSetpoint"
            shadow["Setpoint"] = {**shadow["Setpoint"], key: float(body["SetpointValue"])}
            shadow["Setpoint"]["SetpointStatus"] = body.get("SetpointStatus", "PermanentHold")
        else:
            return self.reply(400, {"message": "Invalid body"})
        puts.append({"command": command, **body})
        self.reply(202, {"TransactionId": secrets.token_urlsafe(8)})

    def log_message(self, format, *args):
        print(self.command, urlparse(self.path).path, args[1] if len(args) > 1 else "", flush=True)


server = ThreadingHTTPServer(("0.0.0.0", 443), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("/certs/fake.pem", "/tmp/key.pem")
server.socket = context.wrap_socket(server.socket, server_side=True)
server.serve_forever()
