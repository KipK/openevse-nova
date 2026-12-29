"""L2: the announcements of Home Assistant (change `m3-mqtt-discovery`, task 4.3; spec `home-assistant-discovery`, design
D5, D6), on `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator
simulator, a vehicle charging at 16 A), with solar charging and load shedding on.

No Home Assistant here: an observer of every topic at the broker plays its part. An entity is shown once its announcement
came, and has its value once its state topic was published after that, for Home Assistant subscribes to the value only then
and the values are not retained. The broker is behind a TCP forwarder (`test_mqtt_state._Proxy`).

L2 evidence only. Switched on by NOVA_L2_MQTT=1 (with HTTP, CONTROL and AUGMENT), esp32s3 only. One unit for the module, in
file order. Logs in `artifacts/mqtt-discovery/`, figures in `artifacts/mqtt-discovery/figures.txt`.
"""
import json
import os
import re
import shutil
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing, state, stats, stats_reset, wait_kind
from mqtt_support import (BASE, STACK_BOUND, Broker, StubBroker, hold_in_reset_until_will, main_stack_high_water, nvs_args,
                          put, release_reset, settings, wait_state)
from rfid_support import (ACCESS, ADDITION_LINE, BADGE_A, SCAN, access, assert_no_identity, document, installer, present,
                          reader)
from shedding_support import Pub, put_shedding
from test_http import wait_until
from test_mqtt_state import AGE_BOUND_S, AVAILABILITY, SESSION_BOUND_B, _debug, _Meter, _Proxy, _Tail
from test_reset import CHARGE_WAIT_S, chain_unit

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

START = "homeassistant/status"
CONFIG = re.compile(r"homeassistant/(\w+)/nova_([0-9a-f]{12})/(\w+)/config")
SENSORS = ("status pause_reason resume_in closed_gates fault_code controller_link warnings current power voltage temperature "
           "session_energy session_charge_time total_energy wifi_signal temporary_limit temporary_limit_left "
           "permitted_current limited_by installer_max_current session_limit_kind session_limit_energy_used "
           "session_limit_time_used").split()
BINARY = "charging problem vehicle_connected boost session_limit_reached".split()
NUMBERS = "current_limit boost_time session_limit_energy session_limit_time".split()
ACTIONS = {**dict.fromkeys("boost_until_unplugged stop_boost clear_session_limit".split(), "button"),
           "temporary_limit_command": "text", "command_refused": "event"}
OPTIONS = ("solar_state solar_reason solar_hold_left solar_current solar_power battery_power shedding_state shedding_reason "
           "shedding_current shedding_power_limit grid_power").split()
SCHEDULE = {"schedule_in_slot": "binary_sensor", "schedule_goal_reached": "binary_sensor", "schedule_goal": "sensor",
            "schedule_next_change": "sensor", "schedule_slots": "sensor"}
BADGES = {"rfid": "sensor", "remote_start": "binary_sensor"}
READ = {**dict.fromkeys(SENSORS + OPTIONS, "sensor"), **dict.fromkeys(BINARY, "binary_sensor")}
WITH_COMMANDS = {**READ, **dict.fromkeys(NUMBERS, "number"), "charging_mode": "select", "charge_enabled": "switch",
                 **ACTIONS}
WITHOUT_COMMANDS = {**READ, **dict.fromkeys([*NUMBERS, "charging_mode"], "sensor"), "charge_enabled": "binary_sensor"}
STEPS = 71  # 63 entities, 8 of them under two components
BOUND_S = 30
LIMITS = "/api/v1/installer/limits"


def _artifacts(name: str = "") -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt-discovery" / name


def _figures(name: str, figures: dict) -> None:
    line = f"4.3 {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


def _store(unit, path: str, body: dict) -> None:
    wait_until(lambda: api(unit, "PUT", path, body, session=True, timeout=30)[0] == 200, timeout_s=120,
               what=f"PUT {path}", step_s=2)


@pytest.fixture(scope="module")
def chain():
    """A charging unit that accepts commands and has never announced anything, with an observer of every topic that was
    there before it started."""
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    _artifacts().mkdir(parents=True, exist_ok=True)
    with Broker() as home, home.subscribe("#") as sub:
        proxy = _Proxy(home.port)
        args, _ = nvs_args(home)
        args[args.index("--mqtt-port") + 1] = str(proxy.port)
        args += ["--mqtt-accept-commands"]
        try:
            with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts("chain"), emu_timeout="3600s",
                            nvs_args=tuple(args)) as unit:
                unit.update(broker=home, sub=sub, proxy=proxy,
                            settings=settings(home, port=proxy.port, accept_commands=True, home_assistant=True))
                wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
                _store(unit, "/api/v1/installer/solar", {
                    "enabled": True, "reference": "grid", "accepted_grid_power_w": 0, "hold_s": 60, "battery": "none",
                    "refresh_delay_s": 30})
                put_shedding(unit, {"enabled": True, "power_limit_w": 500_000, "current_limit_ma": None,
                                    "refresh_delay_s": 30, "fallback": "min", "rise_filter_s": 0})
                wait_state(unit, "connected", 90)
                sub.wait(AVAILABILITY, "online", timeout_s=30)
                yield unit
        finally:
            proxy.close()


def _configs(messages: list) -> list[tuple[float, str, str, dict | None]]:
    """`(time, component, key, announcement)` of the messages on a discovery topic; None is an empty message."""
    return [(m.at, match[1], match[3], json.loads(m.payload) if m.payload else None)
            for m in messages if (match := CONFIG.fullmatch(m.topic))]


def _shown(messages: list) -> dict[str, tuple[str, float, dict]]:
    """`{key: (component, time, announcement)}` of the entities that these messages leave. A key has one component."""
    left: dict[tuple[str, str], tuple[float, dict]] = {}
    for at, component, key, doc in _configs(messages):
        if doc is None:
            left.pop((component, key), None)
        else:
            left[component, key] = at, doc
    assert len({key for _, key in left}) == len(left), sorted(left)
    return {key: (component, at, doc) for (component, key), (at, doc) in left.items()}


def _pass_with_values(unit, mark: int, expected: dict[str, str], timeout_s: float) -> dict[str, tuple[str, float, dict]]:
    """Waits for a pass, all of it since `mark`, that shows `expected` (`{key: component}`), each with a value since."""
    seen: dict = {}

    def ready():
        messages = unit["sub"].since(mark)
        seen["shown"] = shown = _shown(messages)
        last = {m.topic: m.at for m in messages}
        seen["without"] = [
            key for key, (component, at, doc) in shown.items()
            if "stat_t" in doc and component != "event" and last.get(doc["stat_t"].replace("~", doc["~"]), 0) <= at]
        return {k: c for k, (c, _, _) in shown.items()} == expected and not seen["without"]

    try:
        wait_until(ready, timeout_s=timeout_s, what="every entity with its value", step_s=0.2)
    except AssertionError as e:
        got = {k: c for k, (c, _, _) in seen["shown"].items()}
        raise AssertionError(f"{e}; shown and not expected, or the reverse: {sorted(got.items() ^ expected.items())}; "
                             f"without a value: {seen['without']}") from None
    return seen["shown"]


def _retained(unit) -> list:
    """What a client that subscribes now gets under `homeassistant/`."""
    with unit["broker"].subscribe("homeassistant/#") as late:
        time.sleep(2)
        return [m for m in late.messages if m.retain and m.payload]


def _reconnect(unit, meanwhile=lambda: None) -> tuple[int, float]:
    """Cuts the session for 5 s; returns the observer's mark and the time, both at the new session's `online`."""
    sub, proxy = unit["sub"], unit["proxy"]
    proxy.cut()
    try:
        time.sleep(5)
        meanwhile()
        mark = sub.mark()
    finally:
        proxy.restore()
    return mark, sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=120).at


def test_scenario_option_off(chain):
    """Spec "Option off": connected with commands accepted and the option never on: nothing under `homeassistant/`."""
    unit = chain
    time.sleep(12)
    assert not [m for m in unit["sub"].since() if m.topic.startswith("homeassistant/")]


def test_scenario_option_turned_on(chain):
    """Spec "Option turned on": 30 s after the PUT at most, one device with its entities and their values, retained."""
    unit, sub = chain, chain["sub"]
    mark, asked = sub.mark(), time.monotonic()
    put(unit, unit["settings"])
    shown = _pass_with_values(unit, mark, WITH_COMMANDS, BOUND_S + 5)
    took = time.monotonic() - asked
    online = sub.wait(AVAILABILITY, "online", mark=mark).at
    configs = _configs(sub.since(mark))
    _figures("option turned on", {"values_s_after_the_put": round(took, 1), "steps": len(configs),
                                  "first_step_s_after_online": round(configs[0][0] - online, 2),
                                  "pass_s": round(configs[-1][0] - configs[0][0], 1)})
    assert took <= BOUND_S
    assert len(configs) == STEPS

    status, info = api(unit, "GET", "/api/v1/info")
    assert status == 200
    (mac,) = {CONFIG.fullmatch(m.topic)[2] for m in sub.since(mark) if CONFIG.fullmatch(m.topic)}
    assert mac == info["device_id"]
    for key, (_, _, doc) in shown.items():
        assert doc["uniq_id"] == f"nova_{mac}_{key}"
        assert (doc["~"], doc["avty_t"]) == (BASE, "~/availability")
        assert doc["dev"] == {"ids": [f"nova_{mac}"], "mf": "OpenEVSE", "mdl": "Nova", "name": "nova-l2",
                              "sw": info["firmware_version"], "cu": "http://nova-l2.local"}
    assert {m.topic for m in _retained(unit)} == {f"homeassistant/{c}/nova_{mac}/{k}/config" for k, (c, _, _) in shown.items()}


def test_scenario_schedule_turned_on(chain):
    """Spec "Schedule turned on": its five entities, with their values, within 30 s."""
    unit, mark = chain, chain["sub"].mark()
    _store(unit, "/api/v1/schedule", {
        "enabled": True, "sun_outside": False, "goal_wh": None, "random_start_min": 0,
        "time_zone": {"name": "UTC", "offset_min": 0, "summer": None},
        "slots": [{"days": 127, "start_minute": 1320, "end_minute": 360}]})
    shown = _pass_with_values(unit, mark, {**WITH_COMMANDS, **SCHEDULE}, BOUND_S)
    assert shown["charging_mode"][2]["ops"] == ["normal", "off", "solar", "scheduled"]


def test_scenario_installer_maximum_changed(chain):
    """Spec "Installer maximum raised": to 32 A, and the user sets 32 A at once: the announcement of the new maximum comes
    before that value. Then "Installer maximum changed": back to 16 A, announced within 30 s."""
    unit, sub = chain, chain["sub"]
    mark = sub.mark()
    _store(unit, LIMITS, {"max_current_ma": 32_000, "phases": 1})
    status, doc = api(unit, "POST", "/api/v1/commands/permanent-limit", {"limit_ma": 32_000})
    assert status == 200, doc
    value = sub.wait(f"{BASE}/current_limit_ma", "32000", mark=mark, timeout_s=BOUND_S).at
    raised = [at for at, _, key, doc in _configs(sub.since(mark)) if key == "current_limit" and doc and doc["max"] == 32]
    assert raised and raised[0] < value

    mark = sub.mark()
    _store(unit, LIMITS, {"max_current_ma": 16_000, "phases": 1})
    shown = _pass_with_values(unit, mark, {**WITH_COMMANDS, **SCHEDULE}, BOUND_S)
    assert shown["current_limit"][2]["max"] == 16
    assert state(unit)["limits"]["permanent_ma"] == 16_000


def test_scenario_badge_required_then_free(chain):
    """Specs "Badge required", "Start without a badge allowed" and "Access made free" (`m4-mqtt-badge-access`): both
    entities with their values within 30 s, no name on the broker, then none of them."""
    unit, sub = chain, chain["sub"]
    with_schedule = {**WITH_COMMANDS, **SCHEDULE}
    first = sub.mark()
    status, doc = installer(unit, "POST", SCAN, {"name": "Test A"})
    assert status == 200, (status, doc)
    present(unit, BADGE_A, ADDITION_LINE)
    wait_until(lambda: document(unit)["badges"] == ["Test A"], timeout_s=30, what="the badge stored", step_s=0.5)
    reader(unit)
    assert not [m for m in sub.since(first) if m.topic in (f"{BASE}/rfid", f"{BASE}/remote_start")]

    mark = sub.mark()
    _store(unit, ACCESS, {"required": True, "remote_start": True})
    _pass_with_values(unit, mark, {**with_schedule, **BADGES}, BOUND_S)
    assert [m.payload for m in sub.since(mark, f"{BASE}/rfid")][-1] == access(unit) == "waiting"
    assert [m.payload for m in sub.since(mark, f"{BASE}/remote_start")][-1] == "ON"
    assert_no_identity(" ".join(str(m.payload) for m in sub.since(first)), ("Test A",))

    mark = sub.mark()
    _store(unit, ACCESS, {"required": False, "remote_start": False})
    _pass_with_values(unit, mark, with_schedule, BOUND_S)
    assert not {m.topic.split("/")[3] for m in _retained(unit)} & set(BADGES)


def test_scenario_home_assistant_restarted(chain):
    """Spec "Home Assistant restarted": within 30 s of its start message every entity has its value again."""
    unit, mark = chain, chain["sub"].mark()
    unit["broker"].publish(START, "online")
    started = time.monotonic()
    _pass_with_values(unit, mark, {**WITH_COMMANDS, **SCHEDULE}, BOUND_S)
    _figures("Home Assistant restarted", {"values_after_s": round(time.monotonic() - started, 1)})


def test_scenario_reconnection_with_load_shedding_on(chain):
    """Spec "Reconnection with load shedding on", with a meter value every 100 ms: one is read within 3 s of the
    reconnection, none is older than 2 s when read while the whole pass goes out, and no RAPI frame waits 2 s. And "Old
    start message": the retained `online` that the broker holds starts no pass of its own."""
    unit, sub, home = chain, chain["sub"], chain["broker"]
    tail = _Tail(unit["emu_log"])
    meter = None
    try:
        _debug(unit, trace=True)
        meter = _Meter(home)
        time.sleep(2)
        stats_reset(unit)
        lines = len(tail.lines)
        mark, online = _reconnect(unit, lambda: home.publish(START, "online", retain=True))
        _pass_with_values(unit, mark, {**WITH_COMMANDS, **SCHEDULE}, BOUND_S)
        end = max(at for at, *_ in _configs(sub.since(mark)))
        gap_ms = stats(unit)["rapi"]["gap_worst_ms"]
        connected = tail.find(r"mqtt: connected$", lines)[-1][0]
        decoded = [(at, int(v)) for at, v in tail.find(r"mqtt: decoded (\d+)$", lines) if at >= connected]
        ages = [at - meter.sent[v] for at, v in decoded]
        holds = [int(v) for _, v in tail.find(r"mqtt: session holds (\d+) B$", lines)]
        figures = {"first_value_s": round(decoded[0][0] - connected, 2), "age_max_s": round(max(ages), 3),
                   "read": len(decoded), "rapi_gap_worst_ms": gap_ms, "session_bytes": max(holds),
                   "pass_end_s_after_online": round(end - online, 1)}
        _figures("reconnection with load shedding on", figures)
        assert decoded[0][0] - connected <= 3, figures
        assert max(ages) <= AGE_BOUND_S and decoded[-1][0] >= end, figures
        assert 0 < gap_ms < 2000, figures
        assert max(holds) <= SESSION_BOUND_B, figures
        # Past the 10 s that separate two passes.
        time.sleep(max(0.0, online + 25 - time.monotonic()))
        assert len(_configs(sub.since(mark))) == STEPS, "a second pass"
    finally:
        _debug(unit)
        if meter:
            meter.close()
        tail.close()
        Pub(home).clear_retained(START)


def test_pass_on_a_broker_that_sends_nothing(chain):
    """Design D5: with a broker that only answers the subscriptions, a whole pass, every message with the retain flag,
    ends within 30 s of the start of the session. And "Old start message": a retained `online` starts no other pass."""
    unit, mark = chain, chain["sub"].mark()
    try:
        with StubBroker() as stub:
            put(unit, {**unit["settings"], "port": stub.port})

            def whole_pass():
                got = [m for m in stub.messages if CONFIG.fullmatch(m.topic)]
                return got if len(got) >= STEPS else None

            got = wait_until(whole_pass, timeout_s=60, what="a whole pass", step_s=0.2)
            took = got[-1].at - stub.messages[0].at
            _figures("quiet broker", {"session_to_end_of_pass_s": round(took, 1),
                                      "pass_s": round(got[-1].at - got[0].at, 1)})
            assert took <= BOUND_S
            assert all(m.retain for m in got)
            assert len({m.topic for m in got}) == STEPS == len(got)
            assert {k: c for k, (c, _, _) in _shown(got).items()} == {**WITH_COMMANDS, **SCHEDULE}
            first = next(i for i, m in enumerate(stub.messages) if CONFIG.fullmatch(m.topic))
            assert (AVAILABILITY, "online") in [(m.topic, m.payload) for m in stub.messages[:first]]
            # Past the 10 s that separate two passes.
            stub.publish((START, "online"), retained=True)
            time.sleep(12)
            assert len(whole_pass()) == STEPS, "a pass on a retained start message"
    finally:
        put(unit, unit["settings"])
    unit["sub"].wait(AVAILABILITY, "online", mark=mark, timeout_s=90)


def test_scenario_charger_without_power(chain):
    """Spec "Charger without power" and "Charger off during a restart of Home Assistant": the chip held in reset, the broker
    says `offline` within 60 s on the topic that every announcement names, and holds every announcement. Then the unit
    starts again and the values come back."""
    unit = chain
    before = {m.topic for m in _retained(unit)}
    try:
        seconds = hold_in_reset_until_will(unit, unit["sub"])
        _figures("charger without power", {"offline_after_s": round(seconds, 1)})
        assert seconds <= 60
        assert unit["broker"].retained(AVAILABILITY) == "offline"
        kept = _retained(unit)
        assert {m.topic for m in kept} == before and len(kept) == len({**WITH_COMMANDS, **SCHEDULE})
        for m in kept:
            doc = json.loads(m.payload)
            assert doc["avty_t"].replace("~", doc["~"]) == AVAILABILITY
        mark = unit["sub"].mark()
    finally:
        release_reset(unit)
    unit["sub"].wait(AVAILABILITY, "online", mark=mark, timeout_s=120)
    _pass_with_values(unit, mark, {**WITH_COMMANDS, **SCHEDULE}, BOUND_S)


def test_scenario_commands_turned_off(chain):
    """Spec "Commands turned off": within 30 s of the reconnection the actions, the select and the numbers are gone, and
    sensors (a binary sensor for the switch) with the same keys show the values."""
    unit, sub = chain, chain["sub"]
    mark = sub.mark()
    put(unit, {**unit["settings"], "accept_commands": False})
    sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=90)
    _pass_with_values(unit, mark, {**WITHOUT_COMMANDS, **SCHEDULE}, BOUND_S)
    assert len(_retained(unit)) == len({**WITHOUT_COMMANDS, **SCHEDULE})


def test_scenario_option_turned_off(chain):
    """Spec "Option turned off": within 30 s of the reconnection the broker holds nothing of Nova under `homeassistant/`;
    the values go on, and the session after that publishes nothing there."""
    unit, sub = chain, chain["sub"]
    mark = sub.mark()
    put(unit, {**unit["settings"], "home_assistant": False})
    online = sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=90).at
    wait_until(lambda: len(_configs(sub.since(mark))) >= STEPS, timeout_s=60, what="a whole pass", step_s=0.2)
    configs = _configs(sub.since(mark))
    _figures("option turned off", {"removed_s_after_online": round(configs[-1][0] - online, 1)})
    assert configs[-1][0] - online <= BOUND_S
    assert all(doc is None for *_, doc in configs)
    assert _retained(unit) == []

    mark, _ = _reconnect(unit)
    time.sleep(12)
    assert not [m for m in sub.since(mark) if m.topic.startswith("homeassistant/")]
    log = emu_log(unit)
    assert not re.search(r"mqtt: \S+ skipped", log), "a message did not fit"
    assert main_stack_high_water(unit["emu_log"]) <= STACK_BOUND
    _figures("main stack", {"high_water": main_stack_high_water(unit["emu_log"])})
