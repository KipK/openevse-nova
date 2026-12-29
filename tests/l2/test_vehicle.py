"""L2: the values of the car (change `m3-vehicle-data`, task 4.2; specs `vehicle-data`, `session-limits`, `mqtt-control`,
`home-assistant-discovery`, `local-api` "Installer vehicle resource", design I10), on `test_reset.chain_unit` (esp-emu
with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator). Commands are accepted, Home
Assistant is announced and load shedding is on: the house leaves 10 A to the car (`shedding_support.Plant`).

One unit for the module, in file order: the first test stores the vehicle topics that the others use. A Mosquitto
broker behind a TCP forwarder, then `mqtt_support.StubBroker` for the subscriptions that are refused or never answered.

L2 evidence only: no car and no real controller. Switched on by NOVA_L2_MQTT=1 (with HTTP, CONTROL and AUGMENT),
esp32s3 only. Logs in `artifacts/vehicle/`.
"""
import json
import os
import shutil
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing, state, stats, try_state, wait_kind
from mqtt_support import BASE, Broker, StubBroker, nvs_args, put, put_resource, settings, status_of, wait_state
from shedding_support import POWER, Plant, Pub, cap_of, samples, sim_post, wait_uptime
from test_energy_meter import _first_state_after_boot
from test_http import wait_until
from test_mqtt_commands import FILTER, HOME_ASSISTANT, OPTIONS, REFUSED, SET, SUBSCRIBE_WAIT_S, _refused, _use
from test_mqtt_discovery import BOUND_S, _shown
from test_mqtt_state import _Proxy
from test_reset import BANNER, CHARGE_WAIT_S, RESTART, chain_unit
from test_session_limit import SET as LIMIT_COMMAND
from test_session_limit import (CLEAR, STORED, _assert_stays_paused, _command, _frames, _limit,
                                _wait_paused_by_the_limit, _wait_reached)
from test_shedding import EV_A, _input, _live

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

VEHICLE = "/api/v1/installer/vehicle"
SOC, RANGE, TIME_LEFT, CAR_LIMIT = "nova/car/soc", "nova/car/range", "nova/car/time_left", "nova/car/limit"
TOPICS = {"soc_topic": SOC, "range_topic": RANGE, "charge_time_left_topic": TIME_LEFT, "charge_limit_topic": CAR_LIMIT}
OTHER_SOC = "nova/car/battery"
HOUSE_W = 6700  # leaves (9000 - 6700) / 230 = 10 A
REFRESH_DELAY_S = 30  # longer than a new MQTT session
PAST_MIN_OFF_S = 40
SET_SOC = f"{SET}/session_limit_soc_pct"
IN_FORCE = {"target_soc_pct": 80, "reached": False}
REACHED = {"target_soc_pct": 80, "reached": True}


@pytest.fixture(scope="module")
def chain():
    """A unit without a vehicle topic that charges at 10 A under load shedding, with an observer of every topic."""
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    artifacts = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "vehicle"
    image = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    with Broker(config_extra="log_type subscribe") as home, home.subscribe("#") as sub:
        proxy = _Proxy(home.port)
        args, _ = nvs_args(home)
        args[args.index("--mqtt-port") + 1] = str(proxy.port)
        args += ["--mqtt-accept-commands", "--mqtt-home-assistant"]
        try:
            with chain_unit(image, artifacts, emu_timeout="3600s", limit_ma=EV_A * 1000, nvs_args=tuple(args)) as unit:
                sim_post(unit, "/api/ev/mode", {"direct_mode": True})
                sim_post(unit, "/api/ev/direct_current", {"amps": EV_A})
                pub = Pub(home)
                plant = Plant(unit, pub)
                unit.update(broker=home, sub=sub, proxy=proxy, pub=pub, plant=plant,
                            settings=settings(home, port=proxy.port, **OPTIONS))
                try:
                    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
                    wait_state(unit, "connected", 90)
                    _live(unit, HOUSE_W, refresh_delay_s=REFRESH_DELAY_S)
                    yield unit
                finally:
                    plant.close()
                    pub.close()
        finally:
            proxy.close()


def _resource(unit) -> dict:
    status, doc = api(unit, "GET", VEHICLE, session=True)
    assert status == 200, (status, doc)
    return doc


def _subscribed(unit, topic: str) -> int:
    """How many times the broker took this subscription."""
    return len(unit["broker"].log_lines(f" {topic}"))


def _wait_subscribed(unit, before: int, timeout_s: float) -> None:
    """The last of the four topics is taken once more: they are asked in order, one at a time."""
    wait_until(lambda: _subscribed(unit, CAR_LIMIT) > before, timeout_s=timeout_s, what="the vehicle subscriptions",
               step_s=0.2)


def _wait_vehicle(unit, timeout_s: float = 10, **expected) -> dict:
    """The first state whose `vehicle` holds these members."""
    def ready():
        s = try_state(unit)
        vehicle = (s or {}).get("vehicle") or {}
        return s if s and all(k in vehicle and vehicle[k] == v for k, v in expected.items()) else None

    return wait_until(ready, timeout_s=timeout_s, what=f"vehicle {expected}", step_s=0.2)


def _refusals(unit, mark: int) -> list[dict]:
    return [json.loads(m.payload) for m in unit["sub"].since(mark, REFUSED)]


def _ask_soc_limit(unit, percent: int) -> int:
    """Asks a limit over MQTT, then a permanent limit whose effect shows that the command before it was handled. Returns
    the observer's mark before both. Nova takes at most 4 commands in any second of its clock, and this sends 3: the
    second before them is left free."""
    wait_uptime(unit, stats(unit)["uptime_ms"] + 1000)
    mark = unit["sub"].mark()
    unit["broker"].publish(SET_SOC, str(percent))
    for limit in (EV_A * 1000 - 1000, EV_A * 1000):
        unit["broker"].publish(f"{SET}/current_limit_ma", str(limit))
        wait_until(lambda: state(unit)["limits"]["permanent_ma"] == limit, timeout_s=10, what=f"the limit {limit} mA",
                   step_s=0.2)
    return mark


def _distance_units(unit, mark: int) -> dict[str, str]:
    """`{key: unit}` of the two distance entities announced since `mark`."""
    shown = _shown(unit["sub"].since(mark))
    return {key: shown[key][2]["unit_of_meas"] for key in ("vehicle_range", "session_limit_range") if key in shown}


def _wait_distance_unit(unit, mark: int, name: str) -> None:
    expected = {"vehicle_range": name, "session_limit_range": name}
    wait_until(lambda: _distance_units(unit, mark) == expected, timeout_s=BOUND_S, what=f"both entities in {name}",
               step_s=0.5)


# --- the settings and the values ------------------------------------------------------------------------------------

def test_scenario_stored_during_a_charge_with_load_shedding(chain):
    """`vehicle-data` "Stored during a charge with load shedding", `local-api` "Topics stored": the meter is silent
    around the store, so the value load shedding holds after it is the one from before. The four topics are subscribed
    within 10 s, their entities announced, and the permitted current never moves."""
    unit, sub, plant = chain, chain["sub"], chain["plant"]
    assert state(unit)["vehicle"] is None
    empty = _resource(unit)
    assert [empty[k] for k in TOPICS] == [""] * 4 and empty["range_unit"] == "km" and empty["refused"] == [], empty

    before, mark = _subscribed(unit, CAR_LIMIT), sub.mark()
    plant.stop()
    time.sleep(1)  # the last report is read
    held = state(unit)
    assert _input(held)["status"] == "live" and held["shedding"]["state"] == "active", held["shedding"]
    stored = put_resource(unit, VEHICLE, {**TOPICS, "range_unit": "km"})
    after = state(unit)
    assert {k: stored[k] for k in (*TOPICS, "range_unit")} == {**TOPICS, "range_unit": "km"}, stored
    assert set(stored["readings"].values()) == {None}, stored
    was, now = _input(held), _input(after)
    assert (now["status"], now["value_milli"]) == ("live", was["value_milli"]) and now["age_ms"] > was["age_ms"], (was, now)
    plant.running = True

    _wait_subscribed(unit, before, 10)
    for s in [after, *samples(unit, 15)]:
        assert s["shedding"]["state"] == "active" and _input(s)["status"] == "live", s["shedding"]
        assert (cap_of(s), s["limits"]["permitted_ma"]) == (cap_of(held), held["limits"]["permitted_ma"]), s["limits"]
        assert s["status"]["kind"] == "charging", s["status"]
    _wait_distance_unit(unit, mark, "km")


def test_scenario_live_values_and_a_change_of_unit(chain):
    """Live values are in the state and on the published topics. After a change of unit they are unknown until a new
    message, and the same two entities announce `mi` (`home-assistant-discovery` "Unit changed")."""
    unit, sub, pub = chain, chain["sub"], chain["pub"]
    mark = sub.mark()
    for topic, payload in ((SOC, "62.4"), (RANGE, "211"), (TIME_LEFT, "3600"), (CAR_LIMIT, "90")):
        pub.send(topic, payload)
    vehicle = _wait_vehicle(unit, soc_pct=62, range_km=211, charge_limit_pct=90)["vehicle"]
    assert vehicle["soc_age_s"] <= 10 and "range_mi" not in vehicle, vehicle
    left_s = wait_until(lambda: state(unit)["vehicle"]["charge_time_left_s"], timeout_s=5, what="the remaining time")
    assert 3500 <= left_s <= 3600
    for name, payload in (("vehicle_soc_pct", "62"), ("vehicle_range", "211"), ("vehicle_charge_limit_pct", "90")):
        sub.wait(f"{BASE}/{name}", payload, mark=mark, timeout_s=10)
    assert 3500 <= int(sub.wait(f"{BASE}/vehicle_charge_time_left_s", mark=mark, timeout_s=10).payload) <= 3600
    assert sub.since(0, f"{BASE}/session_limit_soc_pct")[-1].payload == "0"
    soc = _resource(unit)["readings"]["soc"]
    assert (soc["value_milli"], soc["retained"]) == (62_400, False), soc

    before, mark = _subscribed(unit, CAR_LIMIT), sub.mark()
    put_resource(unit, VEHICLE, {**TOPICS, "range_unit": "mi"})
    _wait_vehicle(unit, soc_pct=None, range_mi=None, charge_time_left_s=None, charge_limit_pct=None)
    _wait_subscribed(unit, before, 10)
    _wait_distance_unit(unit, mark, "mi")
    pub.send(RANGE, "131")
    assert "range_km" not in _wait_vehicle(unit, range_mi=131)["vehicle"]
    sub.wait(f"{BASE}/vehicle_range", "131", mark=mark, timeout_s=10)


def test_change_of_topic_forgets_the_live_value(chain):
    """Design D1: the values of the car follow the revision that every store moves. A live 85 on the first topic, then a
    store of another topic, same unit, where the broker holds a retained 62: a limit of 80 % can be set and is not
    reached. Fails if core 1 is given `meter_rev`: the 85 is then still the last live value."""
    unit, pub = chain, chain["pub"]
    pub.send(SOC, "85")
    _wait_vehicle(unit, soc_pct=85)
    unit["broker"].publish(OTHER_SOC, "62", retain=True)
    before = _subscribed(unit, CAR_LIMIT)
    put_resource(unit, VEHICLE, {**TOPICS, "soc_topic": OTHER_SOC, "range_unit": "mi"})
    _wait_subscribed(unit, before, 10)
    assert _wait_vehicle(unit, soc_pct=62)["vehicle"]["soc_age_s"] is None
    offset = len(emu_log(unit))
    _command(unit, LIMIT_COMMAND, {"soc_pct": 80})
    for s in samples(unit, 5):
        assert s["session_limit"] == IN_FORCE and s["status"]["kind"] == "charging", (s["session_limit"], s["status"])
    assert _frames(unit, offset) == []

    _command(unit, CLEAR, {})
    pub.clear_retained(OTHER_SOC)
    before = _subscribed(unit, CAR_LIMIT)
    put_resource(unit, VEHICLE, {**TOPICS, "range_unit": "mi"})
    _wait_subscribed(unit, before, 10)


# --- the limit ------------------------------------------------------------------------------------------------------

def test_scenario_limit_reached_repeated_and_kept_by_a_restart(chain):
    """`session-limits` "Eighty percent", "Just below" and "Same limit repeated at a lower value", `mqtt-control`
    "Automation that repeats the limit": the message `80` pauses the charge with one `$FS`. The same limit asked again,
    at 80 %, at 79 % and, after a restart, with no value known, is not refused and starts nothing."""
    unit, pub = chain, chain["pub"]
    pub.send(SOC, "62")
    _wait_vehicle(unit, soc_pct=62)
    offset = len(emu_log(unit))
    _command(unit, LIMIT_COMMAND, {"soc_pct": 80})
    pub.send(SOC, "79.9")
    wait_until(lambda: (_resource(unit)["readings"]["soc"] or {}).get("value_milli") == 79_900, timeout_s=10,
               what="79.9 read", step_s=0.2)
    time.sleep(3)
    s = state(unit)
    assert s["session_limit"] == IN_FORCE and s["status"]["kind"] == "charging", (s["session_limit"], s["status"])
    assert _frames(unit, offset) == []

    pub.send(SOC, "80")
    assert _wait_reached(unit, 10)["session_limit"] == REACHED
    _wait_paused_by_the_limit(unit)
    for value in ("80", "79"):
        pub.send(SOC, value)
        _wait_vehicle(unit, soc_pct=int(value))
        mark = _ask_soc_limit(unit, 80)
        assert _refusals(unit, mark) == [] and _limit(unit) == REACHED
    _assert_stays_paused(unit, offset, PAST_MIN_OFF_S)
    assert _frames(unit, offset) == ["FS"]

    wait_until(lambda: STORED in emu_log(unit)[offset:], timeout_s=30, what="the reached limit stored")
    banners = emu_log(unit).count(BANNER)
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    subscriptions = _subscribed(unit, CAR_LIMIT)
    first = _first_state_after_boot(unit, banners)
    assert first["session_limit"] == REACHED, first["session_limit"]
    boot = emu_log(unit).rfind(BANNER)
    _wait_paused_by_the_limit(unit, ("gate", "user_pause"))
    _wait_subscribed(unit, subscriptions, 60)
    assert state(unit)["vehicle"]["soc_pct"] is None
    mark = _ask_soc_limit(unit, 80)
    assert _refusals(unit, mark) == [] and _limit(unit) == REACHED
    _assert_stays_paused(unit, boot, PAST_MIN_OFF_S)


def test_scenario_retained_value_does_not_stop_and_a_command_without_a_value(chain):
    """`session-limits` "Retained value" and "No state of charge", `mqtt-control` "Car silent" and "Removed without a
    value". The retained `90` is published while Nova is cut from the broker, so it only comes as a replay."""
    unit, sub, pub, broker = chain, chain["sub"], chain["pub"], chain["broker"]
    _command(unit, CLEAR, {})
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to resume")
    pub.send(SOC, "62")
    _wait_vehicle(unit, soc_pct=62)
    offset = len(emu_log(unit))
    _command(unit, LIMIT_COMMAND, {"soc_pct": 80})
    unit["proxy"].cut()
    try:
        broker.publish(SOC, "90", retain=True)
    finally:
        unit["proxy"].restore()
    assert _wait_vehicle(unit, 90, soc_pct=90)["vehicle"]["soc_age_s"] is None
    assert _resource(unit)["readings"]["soc"]["retained"]
    for s in samples(unit, 10):
        assert s["session_limit"] == IN_FORCE and s["status"]["kind"] == "charging", (s["session_limit"], s["status"])

    pub.clear_retained(SOC)
    pub.send(SOC, "unavailable")
    _wait_vehicle(unit, soc_pct=None)
    assert _resource(unit)["readings"]["soc"]["error"] == "not_a_number"
    mark = _ask_soc_limit(unit, 70)
    sub.wait(REFUSED, mark=mark, timeout_s=10)
    assert _refusals(unit, mark) == [{"event_type": "refused", "command": "session_limit_soc_pct",
                                      "reason": "vehicle_value_unavailable"}]
    status, doc = api(unit, "POST", LIMIT_COMMAND, {"soc_pct": 70})
    assert (status, doc["error"]["code"]) == (409, "vehicle_value_unavailable"), (status, doc)
    assert _limit(unit) == IN_FORCE
    broker.publish(SET_SOC, "0")
    wait_until(lambda: _limit(unit) is None, timeout_s=10, what="the limit removed", step_s=0.2)
    assert state(unit)["status"]["kind"] == "charging" and _frames(unit, offset) == []


# --- subscriptions that fail (I10) ----------------------------------------------------------------------------------

def _meter_is_live(unit, stub: StubBroker, watts: int) -> None:
    """A meter value, new at each call, reaches load shedding on the session the unit has had since the start."""
    def ready():
        stub.publish((POWER, str(watts)))
        got = _input(state(unit))
        return got.get("status") == "live" and got["value_milli"] == watts * 1000

    wait_until(ready, timeout_s=10, what=f"{watts} W at load shedding", step_s=0.5)
    assert stub.connections == 1 and status_of(unit)["state"] == "connected"


@pytest.mark.parametrize("answered", [True, False], ids=["refused", "unanswered"])
def test_scenario_vehicle_topic_refused(chain, answered):
    """`mqtt` "Vehicle topic refused", `local-api` "Refused by the broker", I10: the broker refuses the state of charge
    topic, or never answers for it, which counts as a refusal after 10 s. The session stays, load shedding goes on with
    its meter, the other vehicle topics are asked and read, commands act, and `installer/vehicle` names the topic."""
    unit = chain
    unit["plant"].stop()
    home = _subscribed(unit, CAR_LIMIT)
    with StubBroker(refuse=(SOC,)) if answered else StubBroker(hold=(SOC,)) as stub:
        _use(unit, stub)
        wait_until(lambda: SOC in stub.subscriptions, timeout_s=10, what="the state of charge topic asked", step_s=0.1)
        _meter_is_live(unit, stub, 1234)
        if not answered:
            assert _resource(unit)["refused"] == [] and RANGE not in stub.subscriptions
        status = wait_until(lambda: _refused(unit), timeout_s=SUBSCRIBE_WAIT_S + 5, what="the refusal", step_s=0.3)
        assert status["state"] == "connected" and not status["commands_refused"], status
        wait_until(lambda: CAR_LIMIT in stub.subscriptions, timeout_s=10, what="the other vehicle topics asked",
                   step_s=0.1)
        doc = _resource(unit)
        assert (doc["refused"], doc["mqtt_state"]) == (["soc_topic"], "connected"), doc
        stub.publish((RANGE, "150"))
        assert _wait_vehicle(unit, range_mi=150)["vehicle"]["soc_pct"] is None
        stub.publish((f"{SET}/current_limit_ma", "20000"))
        wait_until(lambda: state(unit)["limits"]["permanent_ma"] == 20_000, timeout_s=10, what="a command applied")
        stub.publish((f"{SET}/current_limit_ma", str(EV_A * 1000)))
        wait_until(lambda: state(unit)["limits"]["permanent_ma"] == EV_A * 1000, timeout_s=10, what="a command applied")
        _meter_is_live(unit, stub, 1235)
        assert {FILTER, HOME_ASSISTANT} <= set(stub.subscriptions)
        assert [stub.subscriptions.count(t) for t in TOPICS.values()] == [1] * 4, stub.subscriptions
        if not answered:  # accepted late: a value that comes is read, and the topic no longer said refused
            stub.answer(SOC, True)
            stub.publish((SOC, "62"))
            _wait_vehicle(unit, soc_pct=62)
            assert _resource(unit)["refused"] == []
    put(unit, unit["settings"])
    _wait_subscribed(unit, home, 60)
    assert _resource(unit)["refused"] == []
    unit["plant"].running = True
