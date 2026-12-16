from casona_discovery import __main__ as discovery
from casona_discovery.__main__ import MAX_KNOWN, Announcer
from casona_discovery.candidates import from_esphome, from_onvif, from_tplink

MATCH = b"""<?xml version="1.0"?>
<s:Envelope xmlns:s="http://www.w3.org/2003/05/soap-envelope"
 xmlns:a="http://schemas.xmlsoap.org/ws/2004/08/addressing"
 xmlns:d="http://schemas.xmlsoap.org/ws/2005/04/discovery">
<s:Body><d:ProbeMatches><d:ProbeMatch>
<a:EndpointReference><a:Address>urn:uuid:00000000-0000-4000-8000-000000000001</a:Address></a:EndpointReference>
<d:Scopes>onvif://www.onvif.org/name/TP-IPC onvif://www.onvif.org/hardware/C200 onvif://www.onvif.org/Profile/Streaming</d:Scopes>
<d:XAddrs>http://192.168.1.41:2020/onvif/device_service</d:XAddrs>
</d:ProbeMatch></d:ProbeMatches></s:Body></s:Envelope>"""


def test_esphome_uses_friendly_name_and_mac():
    found = from_esphome(
        "kitchen-node._esphomelib._tcp.local.",
        ["192.168.1.20"],
        {b"friendly_name": b"Kitchen ESP32", b"mac": b"00005e005379", b"version": None},
    )
    assert found == {"source": "esphome", "address": "192.168.1.20", "name": "Kitchen ESP32", "id": "00005e005379"}
    assert from_esphome("x._esphomelib._tcp.local.", [], {b"mac": b"aa"}) is None


def test_untrusted_text_is_cleaned_and_bounded():
    found = from_esphome(
        "n._esphomelib._tcp.local.", ["10.0.0.1"], {b"friendly_name": b"\x1b[31m" + b"a" * 100, b"mac": b"<b>aa</b>"}
    )
    assert found["name"] == "[31m" + "a" * 60
    assert found["id"] == "baab"


def test_onvif_probe_match_uses_sender_address():
    found = from_onvif("192.168.1.41", MATCH)
    assert found == {
        "source": "onvif",
        "address": "192.168.1.41",
        "name": "TP-IPC",
        "id": "urn:uuid:00000000-0000-4000-8000-000000000001",
        "model": "C200",
    }
    assert from_onvif("10.0.0.1", b"<x") is None
    bomb = b'<!DOCTYPE x [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><x>&b;</x>'
    assert from_onvif("10.0.0.1", bomb) is None


def test_tplink_reports_tapo_cameras_plugs_and_hubs():
    for kind, model in (("SMART.IPCAMERA", "C200"), ("SMART.TAPOPLUG", "P110"), ("SMART.TAPOHUB", "H100")):
        found = {"result": {"device_type": kind, "device_model": model, "mac": "AA-BB-CC-DD-EE-FF"}}
        assert from_tplink("10.0.0.9", 20002, found)["id"] == "AA-BB-CC-DD-EE-FF"
    bulb = {"result": {"device_type": "SMART.TAPOBULB", "device_model": "L530", "mac": "AA-BB-CC-DD-EE-00"}}
    assert from_tplink("10.0.0.9", 20002, bulb) is None
    assert from_tplink("10.0.0.9", 20002, {"result": "x"}) is None


def test_kasa_dimmer_discovery_matches_both_protocols_without_claiming_other_models():
    mac = "AA-BB-CC-DD-EE-FF"
    for model in ("HS220(US)", "HS220", "HS2200"):
        legacy = {"mic_type": "IOT.SMARTPLUGSWITCH", "model": model, "mic_mac": mac}
        smart = {"device_type": "SMART.KASASWITCH", "device_model": model, "mac": mac}
        old = from_tplink("10.0.0.9", 9999, {"system": {"get_sysinfo": legacy}})
        new = from_tplink("10.0.0.9", 20002, {"result": smart})
        assert old == new
        if model == "HS2200":
            assert old is None
        else:
            assert old["id"] == mac and old["model"] == model
    assert from_tplink("10.0.0.9", 9999, {"system": []}) is None


def test_hs103_is_only_announced_as_a_legacy_plug():
    info = {"type": "IOT.SMARTPLUGSWITCH", "model": "HS103(US)", "mac": "AA:BB:CC:DD:EE:FF"}
    response = {"system": {"get_sysinfo": info}}
    assert from_tplink("10.0.0.9", 9999, response)["id"] == info["mac"]
    info["model"] = "HS1030"
    assert from_tplink("10.0.0.9", 9999, response) is None
    smart = {"device_type": "SMART.KASASWITCH", "device_model": "HS103", "mac": info["mac"]}
    assert from_tplink("10.0.0.9", 20002, {"result": smart}) is None


def test_announcer_skips_repeats_and_bounds_memory():
    a = Announcer()
    c = {"source": "esphome", "address": "10.0.0.1", "name": "n", "id": "1"}
    a.found(c)
    a.found(dict(c))
    assert a.queue.qsize() == 1
    for i in range(MAX_KNOWN + 10):
        a.found({**c, "id": str(i + 2)})
    assert len(a.known) == MAX_KNOWN


def test_repeat_drops_sightings_not_seen_lately_unless_still_advertised(monkeypatch):
    a = Announcer()
    now = [1000.0]
    monkeypatch.setattr(discovery.time, "monotonic", lambda: now[0])
    camera = {"source": "onvif", "address": "10.0.0.2", "name": "c", "id": "u"}
    node = {"source": "esphome", "address": "10.0.0.3", "name": "n", "id": "m"}
    a.found(camera)
    a.live["n._esphomelib._tcp.local."] = a.found(node)
    now[0] += discovery.EXPIRE_AFTER + 1
    while not a.queue.empty():
        a.queue.get_nowait()
    a.repeat()
    assert [a.queue.get_nowait()] == [node]
    assert list(a.known) == [("esphome", "m")]
