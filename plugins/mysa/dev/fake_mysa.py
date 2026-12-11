import base64
import copy
import hashlib
import hmac
import json
import logging
import os
import secrets
import ssl
import threading
import time
from datetime import UTC, datetime, timedelta
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import jwt
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, rsa
from cryptography.x509.oid import NameOID
from pycognito.aws_srp import (
    G_HEX,
    N_HEX,
    calculate_u,
    compute_hkdf,
    hash_sha256,
    hex_hash,
    hex_to_long,
    long_to_hex,
    pad_hex,
)
from pymysa.const import COGNITO_CLIENT_ID, COGNITO_USER_POOL_ID

log = logging.getLogger("fake_mysa")

HOSTS = ["mysa-backend.mysa.cloud", "cognito-idp.us-east-1.amazonaws.com"]
POOL = COGNITO_USER_POOL_ID
ISSUER = f"https://cognito-idp.us-east-1.amazonaws.com/{POOL}"
EMAIL = os.environ.get("FAKE_MYSA_EMAIL", "demo@example.com")
PASSWORD = os.environ["FAKE_MYSA_PASSWORD"]
N, G = hex_to_long(N_HEX), hex_to_long(G_HEX)
K = hex_to_long(hex_hash("00" + N_HEX + "0" + G_HEX))
SETPOINTS = [5 + 0.5 * i for i in range(51)]
HEATING = {
    "features": {
        "climateControl": {
            "mode": {"userControllable": True, "type": "enum", "validValues": ["off", "heat"]},
            "heat": {"setpoint": {"userControllable": True, "type": "number", "validValues": SETPOINTS}},
        }
    }
}
HOMES = [{"Id": "home-cottage", "Name": "Cottage"}, {"Id": "home-cabin", "Name": "Cabin"}]
RECORDS = {
    "dev-living": {"Id": "dev-living", "Name": "Living room", "Model": "BB-V3-0", "Home": "home-cottage"},
    "dev-den": {"Id": "dev-den", "Name": "Den", "Model": "AC-V1-0", "Home": "home-cottage"},
    "dev-cabin": {"Id": "dev-cabin", "Name": "Cabin", "Model": "BB-V1-0", "Home": "home-cabin"},
}


def _state(temperature: float, humidity: int) -> dict:
    return {
        "latestTelemetry": {"isConnected": True, "reading": {"roomTemperature": temperature, "humidity": humidity}},
        "targetHeat": {"reported": {"setpoint": 21, "lockoutMin": 5, "lockoutMax": 30}},
        "modes": {"reported": {"mode": 4}},
    }


class Cloud:
    def __init__(self) -> None:
        self.lock = threading.Lock()
        self.key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        self.kid = secrets.token_hex(8)
        self.salt = secrets.token_hex(16)
        x = hex_to_long(hex_hash(pad_hex(self.salt) + hash_sha256(f"{POOL.split('_')[1]}{EMAIL}:{PASSWORD}".encode())))
        self.verifier = pow(G, x, N)
        self.challenges: dict[str, tuple[int, int, int]] = {}
        self.refresh_tokens: set[str] = set()
        self.id_tokens: dict[str, float] = {}
        self.states = {
            "dev-living": _state(20.5, 41),
            "dev-den": _state(22.0, 38),
            "dev-cabin": _state(16.0, 55),
        }
        self.counts: dict[str, int] = {}

    def jwks(self) -> dict:
        key = json.loads(jwt.algorithms.RSAAlgorithm.to_jwk(self.key.public_key()))
        return {"keys": [{**key, "kid": self.kid, "alg": "RS256", "use": "sig"}]}

    def tokens(self, refresh: bool) -> dict:
        now = int(time.time())
        claims = {"iss": ISSUER, "exp": now + 3600, "iat": now, "sub": "fake-user"}
        headers = {"kid": self.kid}
        id_token = jwt.encode(
            {**claims, "aud": COGNITO_CLIENT_ID, "token_use": "id", "email": EMAIL}, self.key, "RS256", headers
        )
        access = jwt.encode(
            {**claims, "client_id": COGNITO_CLIENT_ID, "token_use": "access"}, self.key, "RS256", headers
        )
        self.id_tokens[id_token] = now + 3600
        result = {"IdToken": id_token, "AccessToken": access, "ExpiresIn": 3600, "TokenType": "Bearer"}
        if refresh:
            token = secrets.token_urlsafe(48)
            self.refresh_tokens.add(token)
            result["RefreshToken"] = token
        return {"AuthenticationResult": result}

    def initiate(self, body: dict) -> tuple[int, dict]:
        flow = body.get("AuthFlow")
        params = body.get("AuthParameters", {})
        if flow == "USER_SRP_AUTH":
            if params.get("USERNAME") != EMAIL:
                return 400, {"__type": "UserNotFoundException", "message": "User does not exist."}
            a = hex_to_long(params["SRP_A"])
            b = secrets.randbits(1024) % N
            big_b = (K * self.verifier + pow(G, b, N)) % N
            block = base64.b64encode(secrets.token_bytes(64)).decode()
            self.challenges[block] = (a, b, big_b)
            return 200, {
                "ChallengeName": "PASSWORD_VERIFIER",
                "ChallengeParameters": {
                    "SALT": self.salt,
                    "SRP_B": long_to_hex(big_b),
                    "SECRET_BLOCK": block,
                    "USERNAME": EMAIL,
                    "USER_ID_FOR_SRP": EMAIL,
                },
            }
        if flow == "REFRESH_TOKEN_AUTH":
            token = params.get("REFRESH_TOKEN")
            if token not in self.refresh_tokens:
                return 400, {"__type": "NotAuthorizedException", "message": "Invalid Refresh Token"}
            self.refresh_tokens.discard(token)
            self.counts["rotations"] = self.counts.get("rotations", 0) + 1
            return 200, self.tokens(refresh=True)
        return 400, {"__type": "InvalidParameterException", "message": "flow not enabled for this client"}

    def respond(self, body: dict) -> tuple[int, dict]:
        params = body.get("ChallengeResponses", {})
        block = params.get("PASSWORD_CLAIM_SECRET_BLOCK", "")
        challenge = self.challenges.pop(block, None)
        if challenge is None:
            return 400, {"__type": "NotAuthorizedException", "message": "Incorrect username or password."}
        a, b, big_b = challenge
        u = calculate_u(a, big_b)
        s = pow(a * pow(self.verifier, u, N), b, N)
        key = compute_hkdf(bytearray.fromhex(pad_hex(s)), bytearray.fromhex(pad_hex(long_to_hex(u))))
        message = POOL.split("_")[1].encode() + EMAIL.encode() + base64.b64decode(block) + params["TIMESTAMP"].encode()
        expected = base64.b64encode(hmac.new(key, message, hashlib.sha256).digest()).decode()
        if not hmac.compare_digest(expected, params.get("PASSWORD_CLAIM_SIGNATURE", "")):
            return 400, {"__type": "NotAuthorizedException", "message": "Incorrect username or password."}
        return 200, self.tokens(refresh=True)

    def authorized(self, token: str | None) -> bool:
        return token is not None and self.id_tokens.get(token, 0) > time.time()

    def api(self, method: str, path: str, body: dict) -> tuple[int, dict]:
        if method == "GET" and path == "/homes":
            return 200, {"Homes": HOMES}
        if method == "GET" and path == "/devices":
            return 200, {"DevicesObj": RECORDS}
        if method == "GET" and path.startswith("/capabilities/"):
            device = path.rsplit("/", 1)[1]
            if RECORDS.get(device, {}).get("Model", "").startswith("BB"):
                return 200, HEATING
            return 404, {"message": "Not Found"}
        if method == "POST" and path == "/state/batch":
            ids = [i for i in body.get("deviceIds", []) if i in self.states]
            return 200, {i: {"data": copy.deepcopy(self.states[i])} for i in ids}
        if method == "POST" and path.startswith("/state/") and path.endswith("/update"):
            device = path.split("/")[2]
            if device not in self.states:
                return 404, {"message": "Not Found"}
            for section, fields in body.items():
                if section == "source":
                    continue
                target = self.states[device].get(section, {}).get("reported")
                if not isinstance(target, dict) or not isinstance(fields, dict):
                    return 400, {"code": "FST_ERR_VALIDATION", "message": f"body/{section} is not supported"}
                target.update(fields)
            self.counts["writes"] = self.counts.get("writes", 0) + 1
            return 200, {}
        return 404, {"message": "Not Found"}


CLOUD = Cloud()


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, format, *args):
        pass

    def _send(self, status: int, payload: dict, content_type: str = "application/json") -> None:
        data = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("content-type", content_type)
        self.send_header("content-length", str(len(data)))
        if status >= 400 and "__type" in payload:
            self.send_header("x-amzn-ErrorType", payload["__type"])
        self.end_headers()
        self.wfile.write(data)

    def _body(self) -> tuple[bytes, dict]:
        raw = self.rfile.read(int(self.headers.get("content-length") or 0))
        if PASSWORD.encode() in raw:
            CLOUD.counts["password_on_wire"] = CLOUD.counts.get("password_on_wire", 0) + 1
        try:
            return raw, json.loads(raw or b"{}")
        except ValueError:
            return raw, {}

    def do_GET(self) -> None:
        self._handle("GET")

    def do_POST(self) -> None:
        self._handle("POST")

    def _handle(self, method: str) -> None:
        _, body = self._body()
        host = (self.headers.get("host") or "").split(":")[0]
        target = self.headers.get("x-amz-target", "")
        with CLOUD.lock:
            if host.startswith("cognito-idp."):
                if method == "GET" and self.path == f"/{POOL}/.well-known/jwks.json":
                    status, payload = 200, CLOUD.jwks()
                elif target.endswith(".InitiateAuth"):
                    status, payload = CLOUD.initiate(body)
                elif target.endswith(".RespondToAuthChallenge"):
                    status, payload = CLOUD.respond(body)
                else:
                    status, payload = 400, {"__type": "UnknownOperationException", "message": target}
                kind = "application/x-amz-json-1.1"
            elif not CLOUD.authorized(self.headers.get("authorization")):
                status, payload, kind = 401, {"message": "Unauthorized"}, "application/json"
            else:
                status, payload = CLOUD.api(method, self.path, body)
                kind = "application/json"
            counts = dict(CLOUD.counts)
        log.info("%s %s %s %s -> %d %s", method, host, self.path, target.rsplit(".", 1)[-1], status, counts)
        self._send(status, payload, kind)


def certificates(directory: Path) -> ssl.SSLContext:
    now = datetime.now(UTC)
    ca_key = ec.generate_private_key(ec.SECP256R1())
    ca_name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "fake mysa dev CA")])
    ca = (
        x509.CertificateBuilder()
        .subject_name(ca_name)
        .issuer_name(ca_name)
        .public_key(ca_key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - timedelta(minutes=5))
        .not_valid_after(now + timedelta(days=30))
        .add_extension(x509.BasicConstraints(ca=True, path_length=0), critical=True)
        .add_extension(x509.KeyUsage(False, False, False, False, False, True, True, False, False), critical=True)
        .add_extension(x509.SubjectKeyIdentifier.from_public_key(ca_key.public_key()), critical=False)
        .sign(ca_key, hashes.SHA256())
    )
    key = ec.generate_private_key(ec.SECP256R1())
    leaf = (
        x509.CertificateBuilder()
        .subject_name(x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, HOSTS[0])]))
        .issuer_name(ca_name)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - timedelta(minutes=5))
        .not_valid_after(now + timedelta(days=30))
        .add_extension(x509.SubjectAlternativeName([x509.DNSName(h) for h in HOSTS]), critical=False)
        .add_extension(x509.BasicConstraints(ca=False, path_length=None), critical=True)
        .add_extension(x509.ExtendedKeyUsage([x509.oid.ExtendedKeyUsageOID.SERVER_AUTH]), critical=False)
        .add_extension(x509.AuthorityKeyIdentifier.from_issuer_public_key(ca_key.public_key()), critical=False)
        .sign(ca_key, hashes.SHA256())
    )
    private = Path("/tmp/fake-mysa")
    private.mkdir(mode=0o700, exist_ok=True)
    (private / "cert.pem").write_bytes(leaf.public_bytes(serialization.Encoding.PEM))
    (private / "key.pem").write_bytes(
        key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    )
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(private / "cert.pem", private / "key.pem")
    tmp = directory / "ca.pem.tmp"
    tmp.write_bytes(ca.public_bytes(serialization.Encoding.PEM))
    tmp.chmod(0o644)
    tmp.rename(directory / "ca.pem")
    return context


def main() -> None:
    logging.basicConfig(level=logging.INFO, format="%(asctime)s %(name)s: %(message)s")
    context = certificates(Path(os.environ.get("FAKE_MYSA_CA_DIR", "/ca")))
    server = ThreadingHTTPServer(("0.0.0.0", 443), Handler)
    server.socket = context.wrap_socket(server.socket, server_side=True)
    log.info("fake Mysa cloud for %s on :443", EMAIL)
    server.serve_forever()


if __name__ == "__main__":
    main()
