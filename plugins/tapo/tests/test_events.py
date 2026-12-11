from types import SimpleNamespace

from casona_tapo.events import Detector, parse


def message(topic, item, value, operation="Changed"):
    data = SimpleNamespace(SimpleItem=[SimpleNamespace(Name=item, Value=value)])
    body = SimpleNamespace(PropertyOperation=operation, Data=data)
    return SimpleNamespace(Topic=SimpleNamespace(_value_1=topic), Message=SimpleNamespace(_value_1=body))


MOTION = "tns1:RuleEngine/CellMotionDetector/Motion"
PEOPLE = "tns1:RuleEngine/PeopleDetector/People"


def test_parse_reads_topic_operation_and_data_items_only():
    assert parse(message(MOTION, "IsMotion", "true")) == (
        "RuleEngine/CellMotionDetector/Motion",
        "Changed",
        {"IsMotion": "true"},
    )
    assert parse(SimpleNamespace()) is None


def test_motion_fires_once_per_rising_edge_and_not_on_initialized():
    d = Detector(people=False)
    fired = [
        d.update(*parse(message(MOTION, "IsMotion", "true", "Initialized"))),
        d.update(*parse(message(MOTION, "IsMotion", "false"))),
        d.update(*parse(message(MOTION, "IsMotion", "true"))),
        d.update(*parse(message(MOTION, "IsMotion", "true"))),
        d.update(*parse(message(MOTION, "IsMotion", "false"))),
        d.update(*parse(message(MOTION, "IsMotion", "true"))),
    ]
    assert fired == [None, None, "motion_detected", None, None, "motion_detected"]


def test_people_only_when_supported():
    assert Detector(people=False).update(*parse(message(PEOPLE, "IsPeople", "true"))) is None
    assert Detector(people=True).update(*parse(message(PEOPLE, "IsPeople", "true"))) == "person_detected"
    assert Detector(people=True).update("tns1:Other", "Changed", {"IsMotion": "true"}) is None
