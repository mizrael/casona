import asyncio
import json

import pytest

from casona_plugin import Done, Hub, Plugin, PluginError, Problem, PublishError, Redirect, polls
from casona_plugin import hub as hub_module
from casona_plugin.metrics import sample

PREFIX = "hub/plugins/demo/"


class Recorder:
    def __init__(self):
        self.messages = []
        self.failing = False

    async def __call__(self, topic, payload, **properties):
        if self.failing and not topic.startswith(PREFIX + "reply/"):
            raise PublishError("not connected")
        self.messages.append((topic, json.loads(payload) if payload.startswith(b"{") else payload, properties))

    def on(self, topic):
        return [(payload, props) for t, payload, props in self.messages if t == PREFIX + topic]


class DemoPlugin(Plugin):
    def __init__(self):
        self.calls = []

    async def setup(self, data, context, callback):
        self.calls.append("setup")
        if data.get("fail") == "plugin":
            raise PluginError("bad host")
        if data.get("fail") == "detailed":
            raise PluginError(
                "Sign-in refused: wrong email or password",
                reason="wrong_credentials",
                code="NotAuthorized",
                details={"username": "a@b.c", "password": "pw", "nested": [{"api_key": "k", "n": 1}]},
            )
        if data.get("fail") == "crash":
            raise RuntimeError(data["secret"])
        if data.get("oauth"):
            return Redirect(url=callback, context={"step": 2})
        return Done(title="Demo", data=data)

    async def start(self, entry, data, request):
        self.calls.append("start")
        await self.hub.publish_state(entry, "dev", "temp", data.get("temp", 21.5), True, request=request)

    async def command(self, entry, device, entity, name, data, request):
        self.calls.append(("command", request))


def request(request_id="r1", expires_in=10_000, **fields):
    return json.dumps({"id": request_id, "expires": hub_module.now_ms() + expires_in, **fields}).encode()


@pytest.fixture
def setup():
    recorder = Recorder()
    plugin = DemoPlugin()
    return Hub("demo", plugin, recorder), plugin, recorder


def test_private_cgroup_only_and_unlimited_memory(tmp_path):
    membership = tmp_path / "membership"
    membership.write_text("0::/other")
    (tmp_path / "cpu.stat").write_text("usage_usec 300000\nuser_usec 100000\n")
    (tmp_path / "cpu.max").write_text("50000 100000")
    (tmp_path / "memory.current").write_text("1024")
    (tmp_path / "memory.max").write_text("max")
    assert sample(tmp_path, membership) == {}
    membership.write_text("0::/\n")
    assert sample(tmp_path, membership) == {"usage": 300000, "cpu_limit": 0.5, "memory_bytes": 1024}


async def test_metrics_rotate_without_resetting_state_cache(setup):
    hub, _, _ = setup
    await hub.publish_state("e", "d", "x", True, True)
    assert hub.take_counters()["sent_bytes"] > 0
    await hub.publish_state("e", "d", "x", True, True)
    assert hub.take_counters() == {"sent_bytes": 0, "suppressed": 1, "peak": 1}
    assert hub.take_counters() == {"sent_bytes": 0, "suppressed": 0, "peak": 0}


async def test_expired_request_is_ignored(setup):
    hub, plugin, recorder = setup
    await hub.dispatch(PREFIX + "setup", request(expires_in=-1, data={}), PREFIX + "reply/r1", b"r1")
    assert plugin.calls == []
    assert recorder.messages == []


async def test_poll_cadence_is_fixed_on_success_and_backs_off_until_recovery(monkeypatch):
    delays = []

    async def wait(delay):
        delays.append(delay)

    monkeypatch.setattr(asyncio, "sleep", wait)
    schedule = polls(120, retry_max=480, stagger=False)
    await anext(schedule)
    (await anext(schedule)).failed()
    (await anext(schedule)).failed(600)
    await anext(schedule)
    await anext(schedule)
    await schedule.aclose()
    assert delays[:2] == [120, 120]
    assert 216 <= delays[2] <= 240
    assert delays[3:] == [600, 120]


async def test_repeated_request_resends_cached_reply_without_calling_handler(setup):
    hub, plugin, recorder = setup
    for _ in range(2):
        await hub.dispatch(PREFIX + "setup", request(data={"host": "a"}), PREFIX + "reply/r1", b"r1")
    assert plugin.calls == ["setup"]
    replies = recorder.on("reply/r1")
    assert len(replies) == 2
    assert replies[0] == replies[1]
    assert replies[0][0] == {"type": "done", "title": "Demo", "data": {"host": "a"}}
    assert replies[0][1]["correlation"] == b"r1"


async def test_setup_gets_the_callback_and_can_redirect(setup):
    hub, _, recorder = setup
    callback = "https://hub/api/v1/setup/callback"
    await hub.dispatch(PREFIX + "setup", request(data={"oauth": True}, callback=callback), PREFIX + "reply/r1", b"r1")
    assert recorder.on("reply/r1")[0][0] == {"type": "redirect", "url": callback, "context": {"step": 2}}


async def test_plugin_error_becomes_error_reply(setup):
    hub, _, recorder = setup
    await hub.dispatch(PREFIX + "setup", request(data={"fail": "plugin"}), PREFIX + "reply/r1", b"r1")
    assert recorder.on("reply/r1")[0][0] == {"type": "error", "message": "bad host"}


async def test_plugin_error_carries_safe_failure_fields(setup):
    hub, _, recorder = setup
    await hub.dispatch(PREFIX + "setup", request(data={"fail": "detailed"}), PREFIX + "reply/r1", b"r1")
    assert recorder.on("reply/r1")[0][0] == {
        "type": "error",
        "message": "Sign-in refused: wrong email or password",
        "reason": "wrong_credentials",
        "code": "NotAuthorized",
        "details": {"username": "a@b.c", "nested": [{"n": 1}]},
    }


async def test_log_sends_device_reason_code_and_safe_details(setup):
    hub, _, recorder = setup
    await hub.log(
        "warning",
        "Cannot reach the node",
        "e1",
        device="d1",
        reason="bogus",
        code="ECONNREFUSED",
        details={"Refresh_Token": "x", "port": 6053},
    )
    assert recorder.on("log")[0][0] == {
        "level": "warning",
        "entry": "e1",
        "device": "d1",
        "message": "Cannot reach the node",
        "code": "ECONNREFUSED",
        "details": {"port": 6053},
    }


async def test_unexpected_exception_becomes_generic_error_reply(setup, caplog):
    hub, _, recorder = setup
    await hub.dispatch(
        PREFIX + "setup", request(data={"fail": "crash", "secret": "secret-token"}), PREFIX + "reply/r1", b"r1"
    )
    assert recorder.on("reply/r1")[0][0] == {"type": "error", "message": "Internal error"}
    assert "secret-token" not in caplog.text


async def test_start_tags_state_with_request_id_before_replying(setup):
    hub, _, recorder = setup
    await hub.dispatch(PREFIX + "start", request("s1", entry="e1", data={}), PREFIX + "reply/s1", b"s1")
    topics = [t for t, _, _ in recorder.messages]
    assert topics == [PREFIX + "state", PREFIX + "reply/s1"]
    assert recorder.on("state")[0][0] == {
        "entry": "e1",
        "device": "dev",
        "entity": "temp",
        "state": 21.5,
        "available": True,
        "request": "s1",
    }
    assert recorder.on("reply/s1")[0][0] == {"type": "ok"}


async def test_live_state_and_events_wait_for_the_start_reply(setup):
    hub, plugin, recorder = setup
    snapshot = asyncio.Event()
    finish = asyncio.Event()

    async def start(entry, data, request):
        await hub.publish_devices(entry, [], request)
        snapshot.set()
        await finish.wait()
        await hub.publish_state(entry, "d", "x", 1, True, request)

    plugin.start = start
    task = asyncio.create_task(hub.dispatch(PREFIX + "start", request("s1", entry="e")))
    await snapshot.wait()
    live = asyncio.create_task(hub.publish_state("e", "d", "x", 2, True))
    press = asyncio.create_task(hub.fire("e", "press", {}))
    await asyncio.sleep(0)
    finish.set()
    await asyncio.gather(task, live, press)
    assert [t.removeprefix(PREFIX) for t, _, _ in recorder.messages] == [
        "devices",
        "state",
        "reply/s1",
        "state",
        "event",
    ]


async def test_update_entry_retries_until_ok(setup):
    hub, _, recorder = setup
    hub.request_timeout = 0.05
    update = asyncio.create_task(hub.update_entry("e1", {"token": "t"}))
    while len(recorder.on("entry/update")) < 2:
        await asyncio.sleep(0.01)
    sent, props = recorder.on("entry/update")[-1]
    assert sent["entry"] == "e1" and sent["data"] == {"token": "t"}
    assert props["response_topic"] == PREFIX + "reply/" + sent["id"]
    assert len({payload["id"] for payload, _ in recorder.on("entry/update")}) == 1
    await hub.dispatch(PREFIX + "reply/" + sent["id"], b'{"type":"ok"}')
    await asyncio.wait_for(update, 1)


async def test_start_reply_is_error_when_publishing_fails(setup):
    hub, _, recorder = setup
    recorder.failing = True
    await hub.dispatch(PREFIX + "start", request("s1", entry="e1", data={}), PREFIX + "reply/s1", b"s1")
    assert recorder.on("reply/s1")[0][0] == {"type": "error", "message": "Publish failed"}


async def test_non_finite_state_is_published_as_null(setup):
    hub, _, recorder = setup
    await hub.dispatch(PREFIX + "start", request("s1", entry="e1", data={"temp": float("nan")}))
    assert recorder.on("state")[0][0]["state"] is None


async def test_only_unchanged_background_state_is_suppressed(setup):
    hub, _, recorder = setup
    value = {"mode": "heat", "current": 20}
    await hub.publish_state("e", "d", "x", value, True)
    await hub.publish_state("e", "d", "x", {"current": 20, "mode": "heat"}, True)
    value["current"] = 21
    await hub.publish_state("e", "d", "x", value, True)
    value["current"] = 20
    await hub.publish_state("e", "d", "x", value, True)
    await hub.publish_state("e", "d", "x", value, False)
    await hub.publish_state("e", "d", "x", value, False, "cmd")
    await hub.publish_state("other", "d", "x", value, False)
    await hub.publish_devices("e", [])
    await hub.publish_state("e", "d", "x", value, False)
    for _ in range(2):
        await hub.fire("e", "press", {})
    states = [m for m, _ in recorder.on("state")]
    assert [m["state"]["current"] for m in states] == [20, 21, 20, 20, 20, 20, 20]
    assert states[4]["request"] == "cmd"
    assert len(recorder.on("event")) == 2


async def test_uncertain_publish_does_not_hide_recovery_or_reconnect(setup):
    hub, _, recorder = setup
    await hub.publish_state("e", "d", "x", True, True)
    recorder.failing = True
    with pytest.raises(PublishError):
        await hub.publish_state("e", "d", "x", False, True)
    recorder.failing = False
    await asyncio.gather(*(hub.publish_state("e", "d", "x", True, True) for _ in range(3)))
    await hub.announce()
    await hub.publish_state("e", "d", "x", True, True)
    assert len(recorder.on("state")) == 3


async def test_command_receives_request_id(setup):
    hub, plugin, recorder = setup
    fields = {"entry": "e1", "device": "d", "entity": "x", "name": "turn_on", "data": {}}
    await hub.dispatch(PREFIX + "command", request("c1", **fields), PREFIX + "reply/c1", b"c1")
    assert plugin.calls == [("command", "c1")]
    assert recorder.on("reply/c1")[0][0] == {"type": "ok"}


async def test_full_cache_still_answers_duplicates_and_rejects_new_ids(setup, monkeypatch):
    hub, plugin, recorder = setup
    monkeypatch.setattr(hub_module, "CACHE_SIZE", 2)
    for request_id in ("r1", "r2", "r1", "r3"):
        await hub.dispatch(PREFIX + "setup", request(request_id, data={}), PREFIX + "reply/" + request_id)
    assert plugin.calls == ["setup", "setup"]
    assert recorder.on("reply/r1")[1][0]["type"] == "done"
    assert recorder.on("reply/r3")[0][0] == {"type": "error", "message": "Busy"}


async def test_expired_replies_are_evicted(setup, monkeypatch):
    hub, plugin, _ = setup
    monkeypatch.setattr(hub_module, "CACHE_SIZE", 1)
    await hub.dispatch(PREFIX + "setup", request("r1", expires_in=20, data={}))
    await asyncio.sleep(0.03)
    await hub.dispatch(PREFIX + "setup", request("r2", data={}))
    assert plugin.calls == ["setup", "setup"]


async def test_fire_includes_entry_and_optional_keys(setup):
    hub, _, recorder = setup
    await hub.fire("e1", "event", {"event_type": "pressed"}, device="d", entity="bell")
    await hub.fire("e1", "ping", {})
    assert [payload for payload, _ in recorder.on("event")] == [
        {"entry": "e1", "device": "d", "entity": "bell", "name": "event", "data": {"event_type": "pressed"}},
        {"entry": "e1", "name": "ping", "data": {}},
    ]


async def test_update_entry_gives_up_at_deadline_without_exceeding_it(setup):
    hub, _, recorder = setup
    hub.request_timeout = 0.05
    hub.update_deadline = 0.12
    started = hub_module.now_ms()
    with pytest.raises(PluginError):
        await hub.update_entry("e1", {})
    sent = [payload for payload, _ in recorder.on("entry/update")]
    assert len(sent) >= 2
    assert len({payload["id"] for payload in sent}) == 1
    assert all(payload["expires"] <= started + 120 + 5 for payload in sent)


async def test_log_cleans_and_truncates_the_message(setup):
    hub, _, recorder = setup
    await hub.log("warning", "Cannot\nreach\tthe node" + "x" * 300, entry="e1")
    await hub.log("info", "Connected again")
    sent = [payload for payload, _ in recorder.on("log")]
    assert sent[0]["level"] == "warning" and sent[0]["entry"] == "e1"
    assert sent[0]["message"].startswith("Cannot reach the node")
    assert len(sent[0]["message"]) == 256
    assert sent[1] == {"level": "info", "message": "Connected again"}


async def test_log_rejects_unknown_levels(setup):
    hub, _, recorder = setup
    with pytest.raises(ValueError):
        await hub.log("debug", "hi")
    assert recorder.on("log") == []


async def test_problem_logs_changes_once_and_retries_failed_sends(setup):
    hub, _, recorder = setup
    problem = Problem(hub, "e1")
    await problem.clear()
    recorder.failing = True
    await problem.report("warning", "Cannot reach the node")
    recorder.failing = False
    for _ in range(2):
        await problem.report("warning", "Cannot reach the node")
    await problem.report("error", "Sign-in refused: set the node up again")
    await problem.clear()
    await problem.clear()
    assert [(p["level"], p["message"]) for p, _ in recorder.on("log")] == [
        ("warning", "Cannot reach the node"),
        ("error", "Sign-in refused: set the node up again"),
        ("info", "Connected again"),
    ]


async def test_notify_sends_changes_once_and_clears_only_what_it_sent(setup):
    hub, _, recorder = setup
    await hub.notify_clear("filter")
    recorder.failing = True
    await hub.notify("filter", "Filter change due", level="info")
    recorder.failing = False
    for _ in range(2):
        await hub.notify(
            "filter",
            {"en": "Filter\nchange due", "it": "Cambiare il filtro"},
            level="info",
            audience="all",
            entry="e1",
            device="t1",
        )
    await hub.notify("filter", "x" * 150, entry="e1")
    await hub.notify_clear("filter")
    await hub.notify_clear("filter")
    sent = [p for p, _ in recorder.on("notify")]
    assert sent[0] == {
        "key": "filter",
        "level": "info",
        "title": {"en": "Filter change due", "it": "Cambiare il filtro"},
        "audience": "all",
        "entry": "e1",
        "device": "t1",
    }
    assert len(sent[1]["title"]["en"]) == 100
    assert sent[2] == {"key": "filter", "clear": True}
    assert len(sent) == 3


async def test_notify_refuses_bad_input(setup):
    hub, _, recorder = setup
    for call in (
        hub.notify("a b", "x"),
        hub.notify("k", "x", level="debug"),
        hub.notify("k", "x", device="d"),
        hub.notify("k", {"de": "x"}),
        hub.notify("k", "\u202e"),
    ):
        with pytest.raises(ValueError):
            await call
    assert recorder.on("notify") == []
