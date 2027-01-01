"""L2: the values of the car over HTTP (change `m3-http-inputs`, task 4.4; specs `vehicle-data`, `session-limits`,
`home-assistant-discovery` "The source changes", `mqtt` "An HTTP value is published", design I5), on
`test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator).

One unit, in file order. MQTT is disabled from the boot until the last test: the house meter of load shedding, which
leaves 10 A to the car, and the car itself report over HTTP. The same rules over MQTT are in `test_vehicle.py`.

L2 evidence only: no car and no real controller. Switched on by NOVA_L2_MQTT=1 (with HTTP, CONTROL and AUGMENT),
esp32s3 only. Logs in `artifacts/vehicle-http/`.
"""
import os
import shutil
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing, sim, state, wait_kind
from http_input_support import CAR, OK, VEHICLE, HttpPub, code, issue, report, sources
from margins import EMU_SLACK_S
from mqtt_support import BASE, MQTT, Broker, get, put_resource, readings_of, settings, split, wait_state
from shedding_support import LIMIT, LIMIT_W, Plant, Pub, cap_of, samples, sim_post
from test_http import STATION, wait_until
from test_mqtt_discovery import BOUND_S, _shown
from test_mqtt_off_store import _Stream
from test_reset import CHARGE_WAIT_S, chain_unit
from test_session_limit import SET as LIMIT_COMMAND
from test_session_limit import CLEAR, _command, _frames, _limit, _wait_paused_by_the_limit, _wait_reached
from test_shedding import EV_A, MQTT_UP_S, _input, _live
from test_vehicle import HOUSE_W, IN_FORCE, REACHED, _resource, _wait_vehicle
from ws_client import WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

SOC_TOPIC = "nova/car/soc"
NO_TOPIC = {"soc_topic": "", "range_topic": "", "range_unit": "km", "charge_time_left_topic": "", "charge_limit_topic": ""}
INPUTS = ["soc", "range", "charge_time_left", "charge_limit"]
UNKNOWN = dict.fromkeys(("soc_pct", "soc_age_s", "range_km", "range_age_s", "charge_time_left_s", "charge_limit_pct"))
UNPLUGGED_S = 10  # a departure takes two status readings without a car: a shorter unplug is none
PAUSE, RESUME = "/api/v1/commands/pause", "/api/v1/commands/resume"


@pytest.fixture(scope="module")
def unit():
    """A charge at 10 A under load shedding, the meter over HTTP, no MQTT record, no source for the car."""
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    artifacts = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "vehicle-http"
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), artifacts, emu_timeout="3600s",
                    limit_ma=EV_A * 1000) as unit:
        sim_post(unit, "/api/ev/mode", {"direct_mode": True})
        sim_post(unit, "/api/ev/direct_current", {"amps": EV_A})
        issue(unit)
        sources(unit, ("grid_power", "grid_power_limit"))
        pub = HttpPub(unit)
        plant = Plant(unit, pub)
        unit.update(pub=pub, plant=plant)
        try:
            wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
            _live(unit, HOUSE_W)
            yield unit
        finally:
            plant.close()


def _car(unit, **values) -> None:
    answer = report(unit, values, CAR)
    assert answer == OK, (values, answer)


def _vehicle_of(client: WsClient, wanted, timeout_s: float = 10) -> dict | None:
    """The `vehicle` of the first state of the stream that `wanted` accepts."""
    deadline = time.monotonic() + timeout_s
    while True:
        message = client.recv_json(timeout=max(0.1, deadline - time.monotonic()))
        if message.get("type") == "state":
            vehicle = message["state"]["vehicle"]
            if wanted(vehicle):
                return vehicle


def test_scenario_stored_during_a_charge_with_load_shedding(unit):
    """I5, "Stored during a charge with load shedding": with MQTT off and the meter silent around the store, the
    meter's values, their ages and the cap go on as before; only the car appears, without a value, in the state and on the
    stream."""
    plant = unit["plant"]
    assert get(unit)["enabled"] is False and state(unit)["vehicle"] is None
    refused = report(unit, {"soc_pct": 62}, CAR)
    assert code(refused) == (422, "invalid_field"), refused
    unit["pub"].send(LIMIT, LIMIT_W)
    client = WsClient.connect(unit["port"], host=STATION)
    try:
        assert _vehicle_of(client, lambda _: True) is None
        plant.stop()
        held, meter = state(unit), readings_of(unit)
        assert _input(held)["status"] == "live" and held["shedding"]["state"] == "active", held["shedding"]
        stored = put_resource(unit, VEHICLE, {**NO_TOPIC, "http_inputs": INPUTS})
        after, meter_after = state(unit), readings_of(unit)
        plant.running = True
        assert stored["http_inputs"] == INPUTS and set(stored["readings"].values()) == {None}, stored
        for key in ("grid_power", "grid_power_limit"):
            was, now = meter[key], meter_after[key]
            assert now["value_milli"] == was["value_milli"] and 0 < now["age_ms"] - was["age_ms"] < 5000, (key, was, now)
        wait_until(lambda: state(unit)["vehicle"] == UNKNOWN, timeout_s=2 + EMU_SLACK_S, what="the car without a value",
                   step_s=0.2)
        assert _vehicle_of(client, lambda v: v is not None) == UNKNOWN
    finally:
        client.close()
    for s in [after, *samples(unit, 10)]:
        assert s["shedding"]["state"] == "active" and _input(s)["status"] == "live", s["shedding"]
        assert (cap_of(s), s["limits"]["permitted_ma"]) == (cap_of(held), held["limits"]["permitted_ma"]), s["limits"]
        assert s["status"]["kind"] == "charging", s["status"]


def test_scenario_values_nulls_and_a_wrong_unit(unit):
    """"Two values in one report", "Wrong unit", "Display limit" and "An HTTP sender loses SOC": the values of the car in
    the state and on the stream; a report with miles writes nothing; the car's own limit sets none; a null makes the
    state of charge unknown and leaves the limit and the charge."""
    client = WsClient.connect(unit["port"], host=STATION)
    try:
        _car(unit, soc_pct=62.4, range_km=211)
        read = _resource(unit)["readings"]
        assert (read["soc"]["value_milli"], read["range"]["value_milli"]) == (62_400, 211_000), read
        assert abs(read["soc"]["age_ms"] - read["range"]["age_ms"]) <= 1, read
        _car(unit, charge_limit_pct=85, charge_time_left_s=3600)
        s = _wait_vehicle(unit, soc_pct=62, range_km=211, charge_limit_pct=85)
        assert 3590 <= s["vehicle"]["charge_time_left_s"] <= 3600 and s["session_limit"] is None, s["vehicle"]
        assert _vehicle_of(client, lambda v: v and v["soc_pct"] == 62 and v["charge_limit_pct"] == 85)["range_km"] == 211
    finally:
        client.close()
    left = state(unit)["vehicle"]["charge_time_left_s"]
    wait_until(lambda: state(unit)["vehicle"]["charge_time_left_s"] <= left - 3, timeout_s=10, what="the countdown")

    refused = report(unit, {"soc_pct": 70, "range_mi": 131}, CAR)
    assert code(refused) == (422, "invalid_field"), refused
    assert _resource(unit)["readings"]["soc"]["value_milli"] == 62_400

    offset = len(emu_log(unit))
    _command(unit, LIMIT_COMMAND, {"soc_pct": 80})
    _car(unit, soc_pct=None)
    s = _wait_vehicle(unit, soc_pct=None, range_km=211)
    assert _resource(unit)["readings"]["soc"]["error"] == "unavailable"
    for s in samples(unit, 5):
        assert s["session_limit"] == IN_FORCE and s["status"]["kind"] == "charging", (s["session_limit"], s["status"])
    refused = api(unit, "POST", LIMIT_COMMAND, {"soc_pct": 70})
    assert code(refused) == (409, "vehicle_value_unavailable"), refused
    _command(unit, CLEAR, {})
    assert _frames(unit, offset) == []


def test_scenario_remaining_time_needs_a_report_after_a_resume(unit):
    """"Resume without a report": after a pause and a resume the remaining time is unknown until the car reports again."""
    _car(unit, charge_time_left_s=3600)
    wait_until(lambda: state(unit)["vehicle"]["charge_time_left_s"], timeout_s=5, what="the remaining time")
    _command(unit, PAUSE, {})
    wait_kind(unit, "paused", 15)
    wait_until(lambda: api(unit, "POST", RESUME, {})[0] == 200, timeout_s=45, what="a resume accepted", step_s=2)
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    for s in samples(unit, 5):
        assert s["vehicle"]["charge_time_left_s"] is None, s["vehicle"]
    _car(unit, charge_time_left_s=1800)
    left = wait_until(lambda: state(unit)["vehicle"]["charge_time_left_s"], timeout_s=5, what="the new remaining time")
    assert 1790 <= left <= 1800, left


def test_scenario_value_from_before_the_plug_in(unit):
    """"Value from before plug-in": 85 % reported, then the car unplugged and plugged in. A limit of 80 % is set and
    neither the old value nor its repeat reaches it; 40 % then 80 % does, with one `$FS` and the controller asleep."""
    _car(unit, soc_pct=85)
    _wait_vehicle(unit, soc_pct=85)
    sim(unit, "/api/ev/disconnect")
    wait_kind(unit, "disconnected", 30)
    time.sleep(UNPLUGGED_S)
    assert state(unit)["vehicle"]["soc_pct"] == 85
    sim(unit, "/api/ev/connect")
    sim(unit, "/api/ev/request_charge")
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    offset = len(emu_log(unit))
    _command(unit, LIMIT_COMMAND, {"soc_pct": 80})
    for _ in range(3):
        _car(unit, soc_pct=85)
        for s in samples(unit, 2):
            assert s["session_limit"] == IN_FORCE and s["status"]["kind"] == "charging", s["session_limit"]
    _car(unit, soc_pct=40)
    _wait_vehicle(unit, soc_pct=40)
    assert _limit(unit) == IN_FORCE and _frames(unit, offset) == []
    _car(unit, soc_pct=80)
    assert _wait_reached(unit, 5)["session_limit"] == REACHED
    _wait_paused_by_the_limit(unit)
    wait_until(lambda: sim(unit, "/api/evse/status", "GET")["actual_current"] == 0, timeout_s=5, what="no current drawn")
    assert _frames(unit, offset) == ["FS"]


def test_scenario_source_changed_with_home_assistant(unit):
    """"An HTTP value is published" and "The source changes". MQTT is turned on: the 62 % reported over HTTP is on
    `vehicle_soc_pct`, and no topic of the car is subscribed. The state of charge moves to a topic, then back to HTTP: the
    same two entities, by their unique IDs, unknown after each move, then the value of the new source."""
    with Broker(config_extra="log_type subscribe") as broker, broker.subscribe("#") as sub:
        pub = Pub(broker)
        put_resource(unit, VEHICLE, {**NO_TOPIC, "http_inputs": ["soc"]})
        connection = split(settings(broker, accept_commands=True, home_assistant=True))[0]
        put_resource(unit, MQTT, connection)
        wait_state(unit, "connected", MQTT_UP_S)

        def entities(mark: int) -> dict[str, tuple[str, str]]:
            """`{key: (component, unique ID)}` of the two entities, announced since `mark`."""
            def ready():
                shown = _shown(sub.since(mark))
                return shown if {"vehicle_soc", "session_limit_soc"} <= set(shown) else None

            shown = wait_until(ready, timeout_s=MQTT_UP_S + BOUND_S, what="the entities of the car", step_s=0.5)
            assert not {"vehicle_range", "vehicle_charge_limit", "vehicle_charge_time_left"} & set(shown), sorted(shown)
            return {key: (shown[key][0], shown[key][2]["uniq_id"]) for key in ("vehicle_soc", "session_limit_soc")}

        first = entities(0)
        mark = sub.mark()
        _car(unit, soc_pct=62)
        sub.wait(f"{BASE}/vehicle_soc_pct", "62", mark=mark, timeout_s=10)
        assert not broker.log_lines("nova/car/"), broker.log_lines("nova/car/")

        mark = sub.mark()
        put_resource(unit, VEHICLE, {**NO_TOPIC, "soc_topic": SOC_TOPIC, "http_inputs": []})
        wait_until(lambda: broker.log_lines(f" {SOC_TOPIC}"), timeout_s=MQTT_UP_S, what="the topic subscribed")
        assert entities(mark) == first
        sub.wait(f"{BASE}/vehicle_soc_pct", "None", mark=mark, timeout_s=10)
        assert code(report(unit, {"soc_pct": 63}, CAR)) == (422, "invalid_field")
        pub.send(SOC_TOPIC, "55")
        sub.wait(f"{BASE}/vehicle_soc_pct", "55", mark=mark, timeout_s=10)

        mark, asked = sub.mark(), len(broker.log_lines(f" {SOC_TOPIC}"))
        put_resource(unit, VEHICLE, {**NO_TOPIC, "http_inputs": ["soc"]})
        assert entities(mark) == first
        sub.wait(f"{BASE}/vehicle_soc_pct", "None", mark=mark, timeout_s=10)
        pub.send(SOC_TOPIC, "56")  # the former source
        _car(unit, soc_pct=64)
        sub.wait(f"{BASE}/vehicle_soc_pct", "64", mark=mark, timeout_s=10)
        time.sleep(3)
        assert _resource(unit)["readings"]["soc"]["value_milli"] == 64_000
        assert not [m for m in sub.since(mark, f"{BASE}/vehicle_soc_pct") if m.payload in ("55", "56")]
        assert len(broker.log_lines(f" {SOC_TOPIC}")) == asked, "the former topic is subscribed again"
        pub.close()
