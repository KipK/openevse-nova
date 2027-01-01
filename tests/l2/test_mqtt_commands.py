"""L2: commands over MQTT (change `m3-mqtt-discovery`, task 3.2; spec `mqtt-control`, `mqtt` "Subscriptions that may be
refused", design D4, D5), on `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the
OpenEVSE_Emulator simulator, a vehicle charging at 16 A), with commands accepted and Home Assistant announced.

Most tests use a Mosquitto broker behind a TCP forwarder (`test_mqtt_state._Proxy`). Mosquitto never refuses a
SUBSCRIBE, so the last ones use `mqtt_support.StubBroker`. One unit for the module, in file order.

L2 evidence only. Switched on by NOVA_L2_MQTT=1 (with HTTP, CONTROL and AUGMENT), esp32s3 only. Logs in
`artifacts/mqtt-commands/`.
"""
import http.client
import json
import os
import re
import shutil
import threading
import time
from pathlib import Path

import pytest

from console_support import api, bodies, emu_log, pytest_missing, relay_len, relay_text, state, wait_kind
from margins import EMU_SLACK_S
from mqtt_support import (BASE, MQTT, TOPICS, Broker, StubBroker, nvs_args, put, put_resource, readings_of, settings, split,
                          status_of, wait_state)
from shedding_support import Pub
from test_http import STATION, http_request, wait_until
from test_manual_start import WAKE, _plug_in, _unplug
from test_mqtt_state import AVAILABILITY, _debug, _Proxy
from test_reset import CHARGE_WAIT_S, chain_unit

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

SET = f"{BASE}/set"
FILTER = f"{SET}/+"
HOME_ASSISTANT = "homeassistant/status"
REFUSED = f"{BASE}/command_refused"
METER = TOPICS["grid_power_topic"]
OPTIONS = {"accept_commands": True, "home_assistant": True}
MIN_OFF_S = 30
SUBSCRIBE_WAIT_S = 10  # `STEP_TIMEOUT` of `mqtt.rs`


@pytest.fixture(scope="module")
def chain():
    """A charging unit with commands accepted, solar charging and the schedule on (mode Normal), its slot 12 h away at
    any time zone: no clock is set, so mode Scheduled waits."""
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    artifacts = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt-commands"
    image = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    with Broker(config_extra="log_type subscribe") as home, home.subscribe(f"{BASE}/#") as sub:
        proxy = _Proxy(home.port)
        args, _ = nvs_args(home)
        args[args.index("--mqtt-port") + 1] = str(proxy.port)
        args += ["--mqtt-accept-commands", "--mqtt-home-assistant"]
        try:
            with chain_unit(image, artifacts, emu_timeout="3600s", nvs_args=tuple(args)) as unit:
                unit.update(broker=home, sub=sub, proxy=proxy, settings=settings(home, port=proxy.port, **OPTIONS))
                wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
                _store(unit, "/api/v1/installer/solar", {
                    "enabled": True, "reference": "grid", "accepted_grid_power_w": 0, "hold_s": 60, "battery": "none",
                    "refresh_delay_s": 30})
                _store(unit, "/api/v1/schedule", {
                    "enabled": True, "sun_outside": False, "goal_wh": None, "random_start_min": 0,
                    "time_zone": {"name": "UTC", "offset_min": 0, "summer": None},
                    "slots": [{"days": 127, "start_minute": 1320, "end_minute": 360}]})
                _wait_subscribed(unit)
                yield unit
        finally:
            proxy.close()


def _store(unit, path: str, body: dict) -> None:
    wait_until(lambda: api(unit, "PUT", path, body, session=True, timeout=30)[0] == 200, timeout_s=120,
               what=f"PUT {path}", step_s=2)


def _subscribed(unit, topic_filter: str = FILTER) -> int:
    """How many times the broker took this subscription."""
    return len(unit["broker"].log_lines(f" {topic_filter}"))


def _wait_subscribed(unit, before: int = 0) -> None:
    wait_until(lambda: _subscribed(unit) > before, timeout_s=60, what="the command subscription", step_s=0.3)


def _set(unit, name: str, payload: str = "PRESS") -> None:
    unit["broker"].publish(f"{SET}/{name}", payload)


def _wait(unit, check, what: str, timeout_s: float = 10) -> dict:
    """The first state that passes `check`."""
    def ready():
        s = state(unit)
        return s if check(s) else None

    return wait_until(ready, timeout_s=timeout_s, what=what, step_s=0.2)


def _refusals(unit, mark: int) -> list[dict]:
    return [json.loads(m.payload) for m in unit["sub"].since(mark, REFUSED)]


def _home(unit) -> None:
    """Back to the module's broker and settings, with the command subscription taken."""
    before = _subscribed(unit)
    put(unit, unit["settings"])
    _wait_subscribed(unit, before)


def test_scenario_current_limit(chain):
    """Spec "Current limit" and "Accepted command": 10000 mA is the permanent limit, the topic says so within 2 s, and
    nothing is published on `command_refused`. The console is printed: with the trace it times each publication in the
    unit's own clock, which tells a limit applied late from a topic published late."""
    unit, sub = chain, chain["sub"]
    _debug(unit, trace=True)
    try:
        for limit in ("10000", "16000"):
            mark, console = sub.mark(), len(emu_log(unit))
            _set(unit, "current_limit_ma", limit)
            # From its arrival at the broker: starting `docker exec` takes up to a second on a loaded host.
            sent = sub.wait(f"{SET}/current_limit_ma", limit, mark=mark, timeout_s=10).at
            got = sub.wait(f"{BASE}/current_limit_ma", limit, mark=mark, timeout_s=10)
            permanent_ma = state(unit)["limits"]["permanent_ma"]
            steps = re.findall(r"^.*(?:Settings\(UserSettings|mqtt: published in).*$", emu_log(unit)[console:], re.M)
            print(f"{limit} mA: published {got.at - sent:.2f} s after the command (spec 2 s);", *steps, sep="\n  ")
            assert got.at - sent <= 2 + EMU_SLACK_S, f"published {got.at - sent:.1f} s after the command"
            assert permanent_ma == int(limit)
            assert _refusals(unit, mark) == []
    finally:
        _debug(unit)


HTTP_LIMITS = 15_000, 14_000, 13_000, 11_000


def _pause_during_a_stall(unit, pub: Pub, mark: int) -> list[int] | None:
    """The control loop held for 900 ms; meanwhile four permanent limits over HTTP, each on its own connection, then a
    pause over MQTT. The status of the four answers; None if the five were not all held together: esp-emu sometimes
    loses a packet, which then comes a second or more later. They leave 60 ms apart, for it loses more in a burst."""
    json_type = {"Content-Type": "application/json"}
    headers = {"Host": STATION, **json_type}
    offset, paused, answers = len(emu_log(unit)), False, []

    def after(pattern: str) -> dict[str, int]:
        """What `pattern` finds in the console since the start of this try, and when, in guest ms."""
        return {what: int(ms) for ms, what in re.findall(rf"^ *(\d+) .*{pattern}", emu_log(unit)[offset:], re.M)}

    def limits() -> dict[str, int]:
        """Each limit is a settings event, for none was in force before it."""
        return after(r"Settings\(UserSettings \{ mode: Normal, permanent_ma: (\d+)")

    connections = [http.client.HTTPConnection("127.0.0.1", unit["port"], timeout=20) for _ in HTTP_LIMITS]
    try:
        for conn in connections:
            conn.request("GET", "/api/v1/info", headers=headers)  # the connection is open in the guest
            conn.getresponse().read()
        assert http_request(unit["port"], "POST", "/debug/stall", headers=json_type, body=b'{"ms": 900}')[0] == 200
        for conn, limit in zip(connections, HTTP_LIMITS):
            conn.request("POST", "/api/v1/commands/permanent-limit", body=json.dumps({"limit_ma": limit}).encode(),
                         headers=headers)
            time.sleep(0.06)
        pub.send(f"{SET}/charge_enabled", "OFF")
        paused = True
        answers = [conn.getresponse().status for conn in connections]
    except (OSError, http.client.HTTPException):
        pass  # the unit closes a connection left idle for 1 s
    finally:
        for conn in connections:
            conn.close()
    if not paused:
        return None
    if answers and answers != [200] * len(answers):
        return answers
    over = wait_until(lambda: after("control: (stall over)"), timeout_s=10, what="the end of the stall")["stall over"]
    # The pause always comes in the end, or its refusal; and the console a little after the answers.
    stop = wait_until(lambda: after(r"TX \$(FS) ") or unit["sub"].since(mark, REFUSED), timeout_s=30,
                      what="the `$FS` of the pause", step_s=0.2)
    if isinstance(stop, list):
        return answers
    time.sleep(0.5)
    held = [ms - over <= 5 for ms in limits().values()]
    # The `$FS` follows the frames of the limits in the same turn; sent late, the pause takes 1 s or more.
    return answers if held == [True] * 4 and stop["FS"] - over <= 500 else None


def _charge_again_if_paused(unit) -> None:
    """The test before may have left the charge paused."""
    if state(unit)["status"]["kind"] == "paused":
        _charge_again(unit)
    wait_kind(unit, "charging", CHARGE_WAIT_S)


def _charge_again(unit) -> None:
    """A resume, as soon as the minimum off time allows it."""
    wait_until(lambda: api(unit, "POST", "/api/v1/commands/resume", {})[0] == 200, timeout_s=MIN_OFF_S + 15,
               what="a resume accepted", step_s=2)
    wait_kind(unit, "charging", CHARGE_WAIT_S)


def test_scenario_stop_while_other_commands_wait(chain):
    """Spec "Stop while other commands wait": four commands over HTTP hold their places while the control loop is held;
    a pause over MQTT takes the fifth, is not refused, and stops the charge in the turn that follows. Another command
    in its place is busy: L1. Each try costs the minimum off time."""
    unit, mark, pub = chain, chain["sub"].mark(), Pub(chain["broker"])
    pub.send(f"{SET}/charge_enabled", "x")  # its publisher is up before the stall; the payload is refused
    unit["sub"].wait(REFUSED, mark=mark, timeout_s=10)
    mark = unit["sub"].mark()
    answers = None
    try:
        for _ in range(3):
            _set(unit, "current_limit_ma", "16000")
            _wait(unit, lambda s: s["limits"]["permanent_ma"] == 16_000, "none of the four limits in force")
            wait_kind(unit, "charging", CHARGE_WAIT_S)
            answers = _pause_during_a_stall(unit, pub, mark)
            if _refusals(unit, mark) or answers:
                break
            _charge_again(unit)
    finally:
        pub.close()
    assert _refusals(unit, mark) == []
    assert answers == [200] * 4, "the five commands were never held together"
    _wait(unit, lambda s: s["status"]["paused_by"] == "user_pause", "the pause in the state", 15)
    _charge_again(unit)


class _Limits:
    """A new permanent limit every 20 ms, each used once: the limit in force tells when its command was sent."""

    def __init__(self, broker: Broker, first: int):
        self.next, self.sent = first, {}
        self.halt = threading.Event()
        self.pub = Pub(broker)
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self) -> None:
        while not self.halt.wait(0.02):
            self.sent[self.next] = time.monotonic()
            self.pub.send(f"{SET}/current_limit_ma", self.next)
            self.next += 1

    def close(self) -> None:
        self.halt.set()
        self.thread.join(timeout=5)
        self.pub.close()


def test_scenario_option_turned_off(chain):
    """Spec "Option turned off", 4 times: commands sent every 20 ms while the option is stored off. The limit in force is
    one sent before the answer to the PUT. This does not prove INV6, for the window between the store and the end of the
    session is rarely hit: INV6 rests on the L1 property test of `mqtt_commands.rs` and on the structural test
    `mqtt_never_acts.rs`, which allows no `.await` between the admission and the submit."""
    unit = chain
    on, _ = split(unit["settings"])
    first, margins = 6_000, []
    for _ in range(4):
        limits = _Limits(unit["broker"], first)
        try:
            _wait(unit, lambda s: s["limits"]["permanent_ma"] in limits.sent, "commands that act", 60)
            put_resource(unit, MQTT, {**on, "accept_commands": False})
            answered = time.monotonic()
            time.sleep(0.5)
        finally:
            limits.close()
        in_force = state(unit)["limits"]["permanent_ma"]
        margins.append(round(answered - limits.sent[in_force], 2))
        assert limits.sent[in_force] <= answered, f"{in_force} mA was sent after the answer: {margins}"
        assert max(limits.sent.values()) > answered + 0.3, "nothing was sent after the answer"
        first, before = limits.next, _subscribed(unit)
        put_resource(unit, MQTT, on)
    print(f"3.2 option turned off: last command that acted, s before the answer: {margins}")
    _wait_subscribed(unit, before)


def test_scenario_mode(chain):
    """Spec "Mode"."""
    unit = chain
    _set(unit, "mode", "off")
    _wait(unit, lambda s: s["mode"] == "off", "mode Off")
    wait_kind(unit, "paused", 10)
    _set(unit, "current_limit_ma", "16000")
    _set(unit, "mode", "normal")
    _wait(unit, lambda s: s["mode"] == "normal", "mode Normal")
    wait_kind(unit, "charging", CHARGE_WAIT_S)


def test_scenario_boost_until_unplugged(chain):
    """Spec "Boost until unplugged", in mode Scheduled, which waits for the clock."""
    unit = chain
    _set(unit, "mode", "scheduled")
    _wait(unit, lambda s: s["mode"] == "scheduled" and s["status"]["kind"] == "paused", "a wait for the schedule", 20)
    _set(unit, "boost")
    boosted = _wait(unit, lambda s: s["boost"], "the Boost")
    assert boosted["boost"]["left_s"] is None, boosted["boost"]
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the boosted charge")
    _set(unit, "mode", "normal")
    _wait(unit, lambda s: s["mode"] == "normal", "mode Normal")


def test_scenario_resume_too_soon_then_an_old_resume_kept_by_the_broker(chain):
    """Spec "Resume too soon": 10 s after a pause (the stop seen, from which the time counts), refused with the time left, and no `$FE`. Then "Old resume kept by the
    broker": the minimum off time over, a reconnection delivers a retained resume; the charge stays paused. Then "Command
    published with the retain flag": the same while connected."""
    unit, sub, home = chain, chain["sub"], chain["broker"]
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    relay_from, mark = relay_len(unit), sub.mark()
    _set(unit, "charge_enabled", "OFF")
    wait_kind(unit, "paused", 15)
    paused = time.monotonic()
    time.sleep(10)
    _set(unit, "charge_enabled", "ON")
    refusal = json.loads(sub.wait(REFUSED, mark=mark, timeout_s=10).payload)
    left = refusal.pop("retry_after_s")
    assert refusal == {"event_type": "refused", "command": "charge_enabled", "reason": "too_soon"}
    assert 17 <= left <= 21, left

    time.sleep(max(0.0, paused + MIN_OFF_S + 3 - time.monotonic()))
    unit["proxy"].cut()
    home.publish(f"{SET}/charge_enabled", "ON", retain=True)
    try:
        dropped, mark = status_of(unit)["dropped"], sub.mark()
        unit["proxy"].restore()
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=120)
        after = wait_until(lambda: (d := status_of(unit)["dropped"])["retained"] > dropped["retained"] and d,
                           timeout_s=20, what="the retained resume dropped", step_s=0.3)
        assert after["unknown_topic"] == dropped["unknown_topic"]
        # Live now: Mosquitto keeps the flag for a subscription with Retain As Published.
        home.publish(f"{SET}/charge_enabled", "ON", retain=True)
        wait_until(lambda: status_of(unit)["dropped"]["retained"] > after["retained"], timeout_s=10,
                   what="the live retained resume dropped", step_s=0.3)
        time.sleep(3)
        assert state(unit)["status"] == {"kind": "paused", "paused_by": "user_pause", "fault_state": None}
        assert "FE" not in bodies(relay_text(unit, relay_from))
        assert _refusals(unit, mark) == []
    finally:
        Pub(home).clear_retained(f"{SET}/charge_enabled")
    _set(unit, "charge_enabled", "ON")
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after a live resume")


def test_scenario_option_off(chain):
    """Spec "Option off": no command subscription, and the charge goes on."""
    unit = chain
    before, mark = _subscribed(unit), unit["sub"].mark()
    put(unit, {**unit["settings"], "accept_commands": False})
    unit["sub"].wait(AVAILABILITY, "online", mark=mark, timeout_s=90)
    asked, relay_from = _subscribed(unit, HOME_ASSISTANT), relay_len(unit)
    _set(unit, "charge_enabled", "OFF")
    time.sleep(5)
    # The state can follow a pause by 5 s (the next `$GS`): the frame would come at once.
    assert "FS" not in bodies(relay_text(unit, relay_from)) and state(unit)["status"]["kind"] == "charging"
    assert asked and _subscribed(unit) == before
    _home(unit)


def _use(unit, stub: StubBroker, protocol: str = "5") -> None:
    """Points the unit at `stub`; returns once `online` is out."""
    put(unit, settings(stub, protocol=protocol, **OPTIONS))
    wait_until(lambda: stub.latest(AVAILABILITY) == "online", timeout_s=60, what="`online` at the stub", step_s=0.2)


def _refused(unit) -> dict | None:
    """The status, once a subscription of this session was refused (the last error may be of an earlier one)."""
    status = status_of(unit)
    since = status["last_error"] == "refused" and status["last_error_age_ms"] < (status["connected_for_ms"] or 0)
    return status if since else None


def _reads_and_publishes(unit, stub: StubBroker, value: int) -> None:
    """The session goes on: a meter value, new at each call, is read, then published as `grid_power_w` (solar charging is
    on), at most 5 s after the last one, and the unit is still on its first connection."""
    def published() -> bool:
        stub.publish((METER, str(value)))
        return stub.latest(f"{BASE}/grid_power_w") == str(value)

    wait_until(published, timeout_s=20, what=f"{value} W in a new state message", step_s=0.5)
    assert readings_of(unit)["grid_power"]["value_milli"] == value * 1000
    assert stub.connections == 1


@pytest.mark.parametrize("protocol", ["5", "3.1.1"])
def test_scenario_command_topic_refused(chain, protocol):
    """Spec "Command topic refused": the session goes on, the status says `refused` and `commands_refused`, and Home
    Assistant's topic is asked all the same. Asked once per session."""
    unit = chain
    with StubBroker(refuse=(FILTER,)) as stub:
        _use(unit, stub, protocol)
        status = wait_until(lambda: _refused(unit), timeout_s=10, what="the refusal", step_s=0.2)
        assert status["state"] == "connected" and status["commands_refused"], status
        _reads_and_publishes(unit, stub, 1234)
        wait_until(lambda: HOME_ASSISTANT in stub.subscriptions, timeout_s=5, what="the start topic asked")
        # Retain As Published, bit 3, where the protocol has it (design A8).
        assert {f: byte for f, byte in stub.options.items() if byte} == ({FILTER: 8} if protocol == "5" else {})
        time.sleep(2)
        _reads_and_publishes(unit, stub, 1235)
        assert stub.subscriptions.count(FILTER) == 1, stub.subscriptions
        assert status_of(unit)["commands_refused"]
    _home(unit)
    assert not wait_state(unit, "connected", 30)["commands_refused"]


def test_scenario_start_topic_refused(chain):
    """Spec "Start topic refused": the session goes on, and commands are accepted. And "Two commands together": in the
    same packet, a mode then a Boost, which that mode needs."""
    unit = chain
    with StubBroker(refuse=(HOME_ASSISTANT,)) as stub:
        _use(unit, stub)
        status = wait_until(lambda: _refused(unit), timeout_s=10, what="the refusal", step_s=0.2)
        assert status["state"] == "connected" and not status["commands_refused"], status
        _reads_and_publishes(unit, stub, 1234)
        stub.publish((f"{SET}/mode", "solar"), (f"{SET}/boost", "PRESS"))
        _wait(unit, lambda s: s["mode"] == "solar" and s["boost"], "mode Solar and the Boost")
        assert stub.latest(REFUSED) is None
        stub.publish((f"{SET}/mode", "normal"))
        _wait(unit, lambda s: s["mode"] == "normal", "mode Normal")
    _home(unit)


def test_scenario_command_during_the_connection(chain):
    """Spec "Command during the connection": commands that come before the answer to their subscription, and before that
    of Home Assistant's topic, which never comes: they act and are not unknown topics. 10 s without an answer is a
    refusal, and the session goes on."""
    unit = chain
    during = {FILTER: [(f"{SET}/current_limit_ma", "9000")], HOME_ASSISTANT: [(f"{SET}/session_limit_wh", "10000")]}
    with StubBroker(hold=(HOME_ASSISTANT,), before_suback=during) as stub:
        unknown = status_of(unit)["dropped"]["unknown_topic"]
        _use(unit, stub)
        _wait(unit, lambda s: s["limits"]["permanent_ma"] == 9_000 and s["session_limit"], "both commands applied")
        assert status_of(unit)["dropped"]["unknown_topic"] == unknown
        assert not _refused(unit)
        # Commands are taken while the answer is awaited, and meter values read.
        stub.publish((f"{SET}/clear_session_limit", "PRESS"), (f"{SET}/current_limit_ma", "16000"))
        _wait(unit, lambda s: s["limits"]["permanent_ma"] == 16_000 and not s["session_limit"], "commands applied")
        _reads_and_publishes(unit, stub, 1234)
        status = wait_until(lambda: _refused(unit), timeout_s=SUBSCRIBE_WAIT_S + 5,
                            what="no answer counted as a refusal", step_s=0.5)
        assert status["state"] == "connected" and not status["commands_refused"], status
        _reads_and_publishes(unit, stub, 1235)
    _home(unit)


def _refused_at(unit) -> int:
    """When the last subscription was refused, in ms of the session."""
    status = _refused(unit)
    return status["connected_for_ms"] - status["last_error_age_ms"]


@pytest.mark.parametrize("accept", [True, False], ids=["accepted", "refused"])
def test_command_topic_answered_late(chain, accept):
    """Design D5: the command topic has no answer in 10 s and counts as refused. Accepted later, `commands_refused` is
    cleared and commands act. Refused later, while Home Assistant's topic waits for its own answer, it stays, and that
    other topic is not taken for refused."""
    unit = chain
    with StubBroker(hold=(FILTER, HOME_ASSISTANT)) as stub:
        _use(unit, stub)
        status = wait_until(lambda: _refused(unit), timeout_s=SUBSCRIBE_WAIT_S + 5, what="no answer counted as a refusal",
                            step_s=0.5)
        assert status["commands_refused"], status
        wait_until(lambda: HOME_ASSISTANT in stub.subscriptions, timeout_s=5, what="the start topic asked", step_s=0.1)
        given_up = _refused_at(unit)
        stub.answer(FILTER, accept)
        if accept:
            wait_until(lambda: not status_of(unit)["commands_refused"], timeout_s=5, what="commands accepted late",
                       step_s=0.2)
            stub.publish((f"{SET}/current_limit_ma", "9000"))
            _wait(unit, lambda s: s["limits"]["permanent_ma"] == 9_000, "a command applied")
            stub.publish((f"{SET}/current_limit_ma", "16000"))
            _wait(unit, lambda s: s["limits"]["permanent_ma"] == 16_000, "a command applied")
        else:
            time.sleep(2)
            assert status_of(unit)["commands_refused"]
        stub.answer(HOME_ASSISTANT, True)
        time.sleep(1)
        assert abs(_refused_at(unit) - given_up) <= 100, "the start topic was taken for refused"
        _reads_and_publishes(unit, stub, 1234)
    _home(unit)


def test_scenario_manual_start(chain):
    """Spec `mqtt` (change `m5-manual-start`, task 6.3): `charge_enabled` reads `OFF` while a car waits for its start; a
    retained `ON` starts nothing, a live one does."""
    unit, sub, home = chain, chain["sub"], chain["broker"]
    topic, off = f"{BASE}/charge_enabled", {"wake_vehicle": False, "short_charge": False, "manual_start": False}
    _set(unit, "mode", "normal")
    _charge_again_if_paused(unit)
    _store(unit, WAKE, {**off, "manual_start": True})
    try:
        mark = sub.mark()
        _unplug(unit)
        _plug_in(unit)
        sub.wait(topic, "OFF", mark=mark, timeout_s=10)
        assert sub.since(mark, topic)[-1].payload == "OFF"
        relay_from, mark, dropped = relay_len(unit), sub.mark(), status_of(unit)["dropped"]
        home.publish(f"{SET}/charge_enabled", "ON", retain=True)
        wait_until(lambda: status_of(unit)["dropped"]["retained"] > dropped["retained"], timeout_s=20,
                   what="the retained start dropped", step_s=0.3)
        time.sleep(3)
        assert "FE" not in bodies(relay_text(unit, relay_from))
        assert state(unit)["closed_gates"] == ["manual_start"], state(unit)
        Pub(home).clear_retained(f"{SET}/charge_enabled")
        _set(unit, "charge_enabled", "ON")
        sub.wait(topic, "ON", mark=mark, timeout_s=CHARGE_WAIT_S)
        wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after a live start")
        assert bodies(relay_text(unit, relay_from)).count("FE") == 1
        assert _refusals(unit, mark) == []
    finally:
        Pub(home).clear_retained(f"{SET}/charge_enabled")
        _store(unit, WAKE, off)
