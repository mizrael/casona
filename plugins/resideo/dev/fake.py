import base64
import json
import os
import secrets
import ssl
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlencode, urlparse

KEY = os.environ.get("FAKE_KEY", "fake-consumer-key")
SECRET = os.environ.get("FAKE_SECRET", "fake-consumer-secret")
ACCESS_TTL = int(os.environ.get("FAKE_ACCESS_TTL", "60"))

codes: dict[str, str] = {}
tokens = {"refresh": None, "access": None, "expires": 0.0, "refreshes": 0}
posts: list[dict] = []
device = {
    "deviceClass": "Thermostat",
    "deviceType": "Thermostat",
    "deviceID": "LCC-00005E005301",
    "userDefinedDeviceName": "Hall",
    "deviceModel": "T6-T6Pro",
    "isAlive": True,
    "units": "Celsius",
    "indoorTemperature": 20.5,
    "indoorHumidity": 41,
    "allowedModes": ["Heat", "Off", "Cool", "Auto"],
    "minHeatSetpoint": 4.5,
    "maxHeatSetpoint": 32,
    "minCoolSetpoint": 10,
    "maxCoolSetpoint": 37,
    "changeableValues": {
        "mode": "Heat",
        "heatSetpoint": 21,
        "coolSetpoint": 25,
        "thermostatSetpointStatus": "NoHold",
        "nextPeriodTime": "22:00:00",
        "heatCoolMode": "Heat",
        "endHeatSetpoint": None,
        "endCoolSetpoint": None,
    },
}


def issue() -> dict:
    tokens.update(refresh=secrets.token_urlsafe(16), access=secrets.token_urlsafe(16), expires=time.time() + ACCESS_TTL)
    return {"access_token": tokens["access"], "refresh_token": tokens["refresh"], "expires_in": str(ACCESS_TTL)}


class Handler(BaseHTTPRequestHandler):
    def reply(self, status: int, body=None, headers=None):
        data = b"" if body is None else json.dumps(body).encode()
        self.send_response(status)
        for k, v in (headers or {}).items():
            self.send_header(k, v)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def authorized(self, query) -> bool:
        bearer = self.headers.get("Authorization", "") == f"Bearer {tokens['access']}"
        return bearer and time.time() < tokens["expires"] and query.get("apikey") == [KEY]

    def do_GET(self):
        url = urlparse(self.path)
        query = parse_qs(url.query)
        if url.path == "/oauth2/authorize":
            redirect = query.get("redirect_uri", [""])[0]
            if query.get("client_id") != [KEY] or not redirect.endswith("/api/v1/setup/callback"):
                return self.reply(400, {"error": "invalid_client"})
            code = secrets.token_urlsafe(12)
            codes[code] = redirect
            back = urlencode({"code": code, "state": query.get("state", [""])[0]})
            return self.reply(302, None, {"Location": f"{redirect}?{back}"})
        if url.path == "/v2/locations":
            if not self.authorized(query):
                return self.reply(401, {"code": 401, "message": "Unauthorized"})
            return self.reply(200, [{"locationID": 1001, "name": "Home", "devices": [device]}])
        if url.path == "/_log":
            return self.reply(200, {"posts": posts, "refreshes": tokens["refreshes"], "device": device})
        self.reply(404)

    def do_POST(self):
        url = urlparse(self.path)
        query = parse_qs(url.query)
        body = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        if url.path == "/oauth2/token":
            basic = base64.b64encode(f"{KEY}:{SECRET}".encode()).decode()
            if self.headers.get("Authorization") != f"Basic {basic}":
                return self.reply(401, {"error": "invalid_client"})
            form = parse_qs(body.decode())
            grant = form.get("grant_type", [""])[0]
            if grant == "authorization_code":
                code = form.get("code", [""])[0]
                if codes.pop(code, None) != form.get("redirect_uri", [None])[0]:
                    return self.reply(400, {"error": "invalid_grant"})
                return self.reply(200, issue())
            if grant == "refresh_token" and tokens["refresh"] and form.get("refresh_token") == [tokens["refresh"]]:
                tokens["refreshes"] += 1
                return self.reply(200, issue())
            return self.reply(400, {"error": "invalid_grant"})
        if url.path == f"/v2/devices/thermostats/{device['deviceID']}":
            if not self.authorized(query) or query.get("locationId") != ["1001"]:
                return self.reply(401, {"code": 401, "message": "Unauthorized"})
            values = json.loads(body)
            if set(values) != set(device["changeableValues"]) or values["mode"] not in device["allowedModes"]:
                return self.reply(400, {"code": 400, "message": "Invalid changeableValues"})
            posts.append(values)
            device["changeableValues"] = values
            return self.reply(200)
        self.reply(404)

    def log_message(self, format, *args):
        print(self.command, urlparse(self.path).path, args[1] if len(args) > 1 else "", flush=True)


server = ThreadingHTTPServer(("0.0.0.0", 443), Handler)
context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
context.load_cert_chain("/certs/fake.pem", "/tmp/key.pem")
server.socket = context.wrap_socket(server.socket, server_side=True)
server.serve_forever()
