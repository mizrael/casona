from typing import Any

TOPICS = {
    "RuleEngine/CellMotionDetector/Motion": ("IsMotion", "motion_detected"),
    "RuleEngine/PeopleDetector/People": ("IsPeople", "person_detected"),
}
MOTION_TOPIC = "CellMotionDetector"
PEOPLE_TOPIC = "PeopleDetector"


def parse(message: Any) -> tuple[str, str | None, dict[str, str]] | None:
    try:
        topic = str(message.Topic._value_1).strip()
        body = message.Message._value_1
        items = (body.Data.SimpleItem or []) if body.Data is not None else []
        operation = getattr(body, "PropertyOperation", None)
        values = {str(i.Name): str(i.Value) for i in items}
    except AttributeError:
        return None
    return topic.split(":", 1)[-1], operation, values


class Detector:
    def __init__(self, people: bool):
        self.people = people
        self.active: dict[str, bool] = {}

    def update(self, topic: str, operation: str | None, items: dict[str, str]) -> str | None:
        rule = TOPICS.get(topic)
        if rule is None:
            return None
        item, event = rule
        if event == "person_detected" and not self.people:
            return None
        value = items.get(item)
        if value is None:
            return None
        on = value.lower() == "true"
        was = self.active.get(topic, False)
        self.active[topic] = on
        if operation == "Initialized" or not on or was:
            return None
        return event
