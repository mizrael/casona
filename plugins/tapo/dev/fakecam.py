import asyncio
import base64
import datetime as dt
import hashlib
import json
import os
import ssl
import tempfile
import uuid
from xml.etree import ElementTree

from aiohttp import web
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID

IP = os.environ["SIM_CAMERA_IP"]
USER = os.environ.get("SIM_CAMERA_USER", "casona")
PASSWORD = os.environ["SIM_CAMERA_PASSWORD"]
MAC = "54:af:97:00:00:01"
MODEL = "C200"
MOTION_EVERY = float(os.environ.get("SIM_MOTION_EVERY", "15"))
ONVIF = f"http://{IP}:2020/onvif/service"
SOAP = "http://www.w3.org/2003/05/soap-envelope"
NS = (
    f'xmlns:s="{SOAP}" xmlns:tds="http://www.onvif.org/ver10/device/wsdl" '
    'xmlns:tev="http://www.onvif.org/ver10/events/wsdl" xmlns:tt="http://www.onvif.org/ver10/schema" '
    'xmlns:wsnt="http://docs.oasis-open.org/wsn/b-2" xmlns:wsa="http://www.w3.org/2005/08/addressing" '
    'xmlns:wstop="http://docs.oasis-open.org/wsn/t-1" xmlns:tns1="http://www.onvif.org/ver10/topics"'
)
WSSE = "{http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-secext-1.0.xsd}"
WSU = "{http://docs.oasis-open.org/wss/2004/01/oasis-200401-wss-wssecurity-utility-1.0.xsd}"

state = {"private": False, "stok": None}


def now() -> str:
    return dt.datetime.now(dt.UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


def later(seconds: int) -> str:
    return (dt.datetime.now(dt.UTC) + dt.timedelta(seconds=seconds)).strftime("%Y-%m-%dT%H:%M:%SZ")


def envelope(body: str) -> web.Response:
    xml = f'<?xml version="1.0" encoding="UTF-8"?><s:Envelope {NS}><s:Body>{body}</s:Body></s:Envelope>'
    return web.Response(text=xml, content_type="application/soap+xml")


def fault(status: int = 400) -> web.Response:
    body = (
        "<s:Fault><s:Code><s:Value>s:Sender</s:Value></s:Code>"
        '<s:Reason><s:Text xml:lang="en">Not authorized</s:Text></s:Reason></s:Fault>'
    )
    response = envelope(body)
    response.set_status(status)
    return response


def authorized(root: ElementTree.Element) -> bool:
    token = root.find(f".//{WSSE}UsernameToken")
    if token is None:
        return False
    user = token.findtext(f"{WSSE}Username")
    digest = token.findtext(f"{WSSE}Password")
    nonce = token.findtext(f"{WSSE}Nonce")
    created = token.findtext(f"{WSU}Created")
    if None in (user, digest, nonce, created):
        return False
    expected = base64.b64encode(
        hashlib.sha1(base64.b64decode(nonce) + created.encode() + PASSWORD.encode()).digest()
    ).decode()
    return user == USER and digest == expected


def motion_message(on: bool) -> str:
    return (
        "<wsnt:NotificationMessage>"
        '<wsnt:Topic Dialect="http://www.onvif.org/ver10/tev/topicExpression/ConcreteSet">'
        "tns1:RuleEngine/CellMotionDetector/Motion</wsnt:Topic>"
        f'<wsnt:Message><tt:Message UtcTime="{now()}" PropertyOperation="Changed">'
        '<tt:Source><tt:SimpleItem Name="VideoSourceConfigurationToken" Value="vsconf"/></tt:Source>'
        f'<tt:Data><tt:SimpleItem Name="IsMotion" Value="{"true" if on else "false"}"/></tt:Data>'
        "</tt:Message></wsnt:Message></wsnt:NotificationMessage>"
    )


async def onvif(request: web.Request) -> web.Response:
    root = ElementTree.fromstring(await request.read())
    body = root.find(f"{{{SOAP}}}Body")
    if body is None or len(body) == 0:
        return fault()
    action = body[0].tag.rsplit("}", 1)[-1]
    if action == "GetSystemDateAndTime":
        return envelope(
            "<tds:GetSystemDateAndTimeResponse><tds:SystemDateAndTime>"
            "<tt:DateTimeType>Manual</tt:DateTimeType><tt:DaylightSavings>false</tt:DaylightSavings>"
            "</tds:SystemDateAndTime></tds:GetSystemDateAndTimeResponse>"
        )
    if not authorized(root):
        return fault()
    match action:
        case "GetServices":
            services = "".join(
                f"<tds:Service><tds:Namespace>{ns}</tds:Namespace><tds:XAddr>{ONVIF}</tds:XAddr>"
                "<tds:Version><tt:Major>2</tt:Major><tt:Minor>60</tt:Minor></tds:Version></tds:Service>"
                for ns in ("http://www.onvif.org/ver10/device/wsdl", "http://www.onvif.org/ver10/events/wsdl")
            )
            return envelope(f"<tds:GetServicesResponse>{services}</tds:GetServicesResponse>")
        case "GetDeviceInformation":
            return envelope(
                "<tds:GetDeviceInformationResponse><tds:Manufacturer>TP-Link</tds:Manufacturer>"
                f"<tds:Model>{MODEL}</tds:Model><tds:FirmwareVersion>1.0</tds:FirmwareVersion>"
                "<tds:SerialNumber>sim</tds:SerialNumber><tds:HardwareId>1.0</tds:HardwareId>"
                "</tds:GetDeviceInformationResponse>"
            )
        case "GetNetworkInterfaces":
            return envelope(
                '<tds:GetNetworkInterfacesResponse><tds:NetworkInterfaces token="eth0">'
                f"<tt:Enabled>true</tt:Enabled><tt:Info><tt:Name>eth0</tt:Name><tt:HwAddress>{MAC}</tt:HwAddress>"
                "<tt:MTU>1500</tt:MTU></tt:Info></tds:NetworkInterfaces></tds:GetNetworkInterfacesResponse>"
            )
        case "GetEventProperties":
            return envelope(
                "<tev:GetEventPropertiesResponse>"
                "<tev:TopicNamespaceLocation>http://www.onvif.org/onvif/ver10/topics/topicns.xml</tev:TopicNamespaceLocation>"
                "<wsnt:FixedTopicSet>true</wsnt:FixedTopicSet>"
                '<wstop:TopicSet><tns1:RuleEngine wstop:topic="true"><CellMotionDetector><Motion wstop:topic="true"/>'
                "</CellMotionDetector></tns1:RuleEngine></wstop:TopicSet>"
                "<wsnt:TopicExpressionDialect>http://www.onvif.org/ver10/tev/topicExpression/ConcreteSet</wsnt:TopicExpressionDialect>"
                "<tev:MessageContentFilterDialect>http://www.onvif.org/ver10/tev/messageContentFilter/ItemFilter</tev:MessageContentFilterDialect>"
                "<tev:MessageContentSchemaLocation>http://www.onvif.org/onvif/ver10/schema/onvif.xsd</tev:MessageContentSchemaLocation>"
                "</tev:GetEventPropertiesResponse>"
            )
        case "CreatePullPointSubscription":
            sub = uuid.uuid4().hex
            request.app["subs"][sub] = asyncio.Queue(maxsize=64)
            return envelope(
                "<tev:CreatePullPointSubscriptionResponse><tev:SubscriptionReference>"
                f"<wsa:Address>{ONVIF}?sub={sub}</wsa:Address></tev:SubscriptionReference>"
                f"<wsnt:CurrentTime>{now()}</wsnt:CurrentTime><wsnt:TerminationTime>{later(600)}</wsnt:TerminationTime>"
                "</tev:CreatePullPointSubscriptionResponse>"
            )
        case "Renew":
            return envelope(
                f"<wsnt:RenewResponse><wsnt:TerminationTime>{later(600)}</wsnt:TerminationTime>"
                f"<wsnt:CurrentTime>{now()}</wsnt:CurrentTime></wsnt:RenewResponse>"
            )
        case "Unsubscribe":
            request.app["subs"].pop(request.query.get("sub", ""), None)
            return envelope("<wsnt:UnsubscribeResponse/>")
        case "SetSynchronizationPoint":
            return envelope("<tev:SetSynchronizationPointResponse/>")
        case "PullMessages":
            queue = request.app["subs"].get(request.query.get("sub", ""))
            if queue is None:
                return fault()
            messages = []
            try:
                messages.append(await asyncio.wait_for(queue.get(), 20))
                while not queue.empty():
                    messages.append(queue.get_nowait())
            except TimeoutError:
                pass
            return envelope(
                f"<tev:PullMessagesResponse><tev:CurrentTime>{now()}</tev:CurrentTime>"
                f"<tev:TerminationTime>{later(600)}</tev:TerminationTime>{''.join(messages)}</tev:PullMessagesResponse>"
            )
    return fault()


def tapo_reply(method: str) -> dict:
    match method:
        case "getDeviceInfo":
            info = {"device_type": "SMART.IPCAMERA", "device_model": MODEL, "mac": MAC.replace(":", "-").upper()}
            return {"method": method, "result": {"device_info": {"basic_info": info}}, "error_code": 0}
        case "getLensMaskConfig":
            enabled = "on" if state["private"] else "off"
            return {
                "method": method,
                "result": {"lens_mask": {"lens_mask_info": {"enabled": enabled}}},
                "error_code": 0,
            }
        case _:
            return {"method": method, "result": {}, "error_code": -40106}


async def tapo_login(request: web.Request) -> web.Response:
    body = await request.json()
    params = body.get("params", {})
    if body.get("method") != "login" or "password" not in params:
        return web.json_response({"error_code": -40401})
    hashed = hashlib.md5(PASSWORD.encode()).hexdigest().upper()
    if params.get("username") != USER or params.get("password") != hashed:
        return web.json_response({"error_code": -40401, "result": {"data": {"code": -40411}}}, status=401)
    state["stok"] = uuid.uuid4().hex
    return web.json_response({"error_code": 0, "result": {"stok": state["stok"], "user_group": "root"}})


async def tapo_ds(request: web.Request) -> web.Response:
    if request.match_info["stok"] != state["stok"]:
        return web.json_response({"error_code": -40401})
    body = await request.json()
    responses = []
    for item in body.get("params", {}).get("requests", []):
        method = item.get("method")
        if method == "setLensMaskConfig":
            state["private"] = item["params"]["lens_mask"]["lens_mask_info"]["enabled"] == "on"
            responses.append({"method": method, "result": {}, "error_code": 0})
        else:
            responses.append(tapo_reply(method))
    return web.json_response({"error_code": 0, "result": {"responses": responses}})


async def motion(app: web.Application) -> None:
    while True:
        await asyncio.sleep(MOTION_EVERY)
        for on in (True, False):
            for queue in app["subs"].values():
                if not queue.full():
                    queue.put_nowait(motion_message(on))
            await asyncio.sleep(2)


def tls_context() -> ssl.SSLContext:
    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "sim-camera")])
    cert = (
        x509.CertificateBuilder()
        .subject_name(name)
        .issuer_name(name)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(dt.datetime.now(dt.UTC) - dt.timedelta(days=1))
        .not_valid_after(dt.datetime.now(dt.UTC) + dt.timedelta(days=30))
        .sign(key, hashes.SHA256())
    )
    directory = tempfile.mkdtemp()
    cert_path, key_path = os.path.join(directory, "c.pem"), os.path.join(directory, "k.pem")
    with open(cert_path, "wb") as f:
        f.write(cert.public_bytes(serialization.Encoding.PEM))
    with open(key_path, "wb") as f:
        f.write(
            key.private_bytes(
                serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()
            )
        )
    context = ssl.create_default_context(ssl.Purpose.CLIENT_AUTH)
    context.load_cert_chain(cert_path, key_path)
    return context


async def main() -> None:
    onvif_app = web.Application()
    onvif_app["subs"] = {}
    onvif_app.router.add_post("/onvif/{path:.*}", onvif)
    tapo_app = web.Application()
    tapo_app.router.add_post("/", tapo_login)
    tapo_app.router.add_post("/stok={stok}/ds", tapo_ds)
    for app, port, context in ((onvif_app, 2020, None), (tapo_app, 443, tls_context())):
        runner = web.AppRunner(app, access_log=None)
        await runner.setup()
        await web.TCPSite(runner, "0.0.0.0", port, ssl_context=context).start()
    print(json.dumps({"sim_camera": IP}), flush=True)
    await motion(onvif_app)


if __name__ == "__main__":
    asyncio.run(main())
