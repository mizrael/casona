import math

import pytest
from aioesphomeapi import (
    BinarySensorInfo,
    BinarySensorState,
    ButtonInfo,
    DeviceInfo,
    EventInfo,
    LightInfo,
    LightState,
    SensorInfo,
    SensorState,
    SwitchInfo,
    SwitchState,
    TextSensorInfo,
)
from casona_plugin import Device, Entity

from casona_esphome.mapping import base_key, device_key, entity_keys, sanitize_key, to_device, to_entity, to_value


@pytest.mark.parametrize(
    ("raw", "expected"),
    [
        ("living_room_temp", "living_room_temp"),
        ("Living-Room Temp", "living_room_temp"),
        ("x" * 80, "x" * 64),
        ("", "entity"),
    ],
)
def test_sanitize_key(raw, expected):
    assert sanitize_key(raw) == expected


def test_base_key_falls_back_to_name_when_object_id_missing():
    assert base_key(SensorInfo(object_id="", name="Outdoor Temp")) == "outdoor_temp"


def test_entity_keys_disambiguate_collisions_deterministically():
    infos = [
        SwitchInfo(object_id="relay", name="Relay", key=2),
        SensorInfo(object_id="relay", name="Relay", key=1),
        SensorInfo(object_id="relay", name="Relay", key=3, device_id=7),
        SensorInfo(object_id="t" * 70, name="Long", key=4),
        BinarySensorInfo(object_id="t" * 70, name="Long", key=5),
        SensorInfo(object_id="door", name="Door", key=6),
        TextSensorInfo(object_id="relay", name="Relay", key=8),
    ]
    keys = entity_keys(infos)
    assert keys == {
        (0, 2): "relay_switch",
        (0, 1): "relay_sensor",
        (7, 3): "relay_sensor_7",
        (0, 4): "t" * 57 + "_sensor",
        (0, 5): "t" * 50 + "_binary_sensor",
        (0, 6): "door",
    }
    assert entity_keys(list(reversed(infos))) == keys


def test_device_key_strips_separators():
    assert device_key("00:00:5E:00:53:79") == "00005e005379"


@pytest.mark.parametrize(
    ("info", "expected"),
    [
        (
            SensorInfo(object_id="temp", name="Temp", unit_of_measurement="°C"),
            Entity(key="temp", kind="sensor", name="Temp", unit="°C"),
        ),
        (SensorInfo(object_id="count", name="Count"), Entity(key="count", kind="sensor", name="Count")),
        (BinarySensorInfo(object_id="door", name="Door"), Entity(key="door", kind="binary", name="Door")),
        (SwitchInfo(object_id="relay", name="Relay"), Entity(key="relay", kind="switch", name="Relay")),
        (LightInfo(object_id="lamp", name="Lamp"), Entity(key="lamp", kind="switch", name="Lamp")),
        (ButtonInfo(object_id="restart", name="Restart"), Entity(key="restart", kind="button", name="Restart")),
        (EventInfo(object_id="bell", name="Bell"), None),
        (TextSensorInfo(object_id="ip", name="IP"), None),
    ],
)
def test_to_entity(info, expected):
    assert to_entity(info, info.object_id) == expected


@pytest.mark.parametrize(
    ("state", "expected"),
    [
        (SensorState(state=21.5), 21.5),
        (SensorState(state=math.nan), None),
        (SensorState(state=math.inf), None),
        (SensorState(state=1.0, missing_state=True), None),
        (BinarySensorState(state=True), True),
        (BinarySensorState(state=True, missing_state=True), None),
        (SwitchState(state=False), False),
        (LightState(state=True, brightness=0.5), True),
    ],
)
def test_to_value(state, expected):
    assert to_value(state) == expected


def test_to_device():
    info = DeviceInfo(name="sim-node", friendly_name="Sim Node", mac_address="00:00:5E:00:53:79", model="host")
    entities = [Entity(key="temp", kind="sensor", name="Temp")]
    assert to_device(info, entities) == Device(
        key="00005e005379", name="Sim Node", model="host", manufacturer="Espressif", entities=entities
    )
