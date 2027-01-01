"""L2: electrical readings over HTTP on the full chain (change `m3-http-inputs`, tasks 4.2 and 4.3; specs `http-inputs`,
`load-shedding`, `solar-divert`, `mqtt` "Only selected topics feed the shared readings", design I1 to I3):
`test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator).

One unit, in file order, set up as the one of `test_shedding.py`: single-phase, 32 A, a vehicle that draws what the pilot
allows, a 9000 W limit. MQTT is disabled from the boot and for the first half: the house plant of `shedding_support`
reports over HTTP (`http_input_support.HttpPub`), so the timings of load shedding are the scenarios of
`test_shedding.py` themselves. Then a Mosquitto broker comes in, for sources of both kinds and for the solar scenarios,
which use the helpers of `test_solar.py`. The overrun signal (`m5-overrun-signal` 6.4) runs its scenarios of
`test_shedding.py` over HTTP alone, then beside a meter over MQTT.

Oracles: `GET /api/v1/state`, the relay's frame log (`$SC`, `$FS`, `$FE`) and the simulator's current.

L2 evidence only: a simulated controller and vehicle. Switched on by NOVA_L2_MQTT=1 (with HTTP, CONTROL and AUGMENT),
esp32s3 only. Logs and `figures.txt` in `artifacts/http-inputs/`.
"""
import json
import os
import shutil
import time
from pathlib import Path

import pytest

# As modules: their tests are not collected again here.
import test_shedding
import test_solar
from console_support import JSON, api, emu_log, pytest_missing, state, stats
from http_input_support import (BATTERY, CAR, METER, OK, VEHICLE, HeldReport, HttpPub, code, issue, report, revoke,
                                sources)
from mqtt_support import MQTT, Broker, get, put_resource, readings_of, settings, split, wait_state
from ota_chain import ChainEmu, wait_confirmed
from shedding_support import (L1, L2, L3, LIMIT_W, POWER, SIGNAL, VOLTS, Pace, Plant, Pub, Relay, brief, cap_of,
                              put_shedding, samples, sim_get, sim_post, wait_for, wait_uptime)
from test_http import STATION, http_request, wait_until
from test_reset import RESTART, chain_unit
from test_shedding import EV_A, LIMITS, MQTT_UP_S, _after_boot, _banners, _cap, _input, _live, _shedding

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

HOUSE_W = 6240  # leaves (9000 - 6240) / 230 = 12 A
ALONE = ("grid_power", "grid_power_limit")
CAR_SOURCES = {"soc_topic": "", "range_topic": "", "range_unit": "km", "charge_time_left_topic": "",
               "charge_limit_topic": "", "http_inputs": ["soc"]}


def _artifacts() -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "http-inputs"


def _figures(name: str, figures: dict) -> None:
    line = f"4.x {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


@pytest.fixture(scope="module")
def unit():
    """No MQTT record at all; a token, and grid power and its dynamic limit over HTTP."""
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    shutil.rmtree(_artifacts(), ignore_errors=True)
    _artifacts().mkdir(parents=True)
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts() / "chain", emu_timeout="3600s",
                    limit_ma=EV_A * 1000) as unit:
        sim_post(unit, "/api/ev/mode", {"direct_mode": True})
        sim_post(unit, "/api/ev/direct_current", {"amps": EV_A})
        issue(unit)
        sources(unit, ALONE)
        pub = HttpPub(unit)
        plant = Plant(unit, pub)
        unit.update(pub=pub, plant=plant, relay=Relay(unit))
        try:
            yield unit
        finally:
            plant.close()


@pytest.fixture(scope="module")
def mixed(unit):
    """The unit with a broker: L3 and battery power reach Nova over MQTT, the rest over HTTP."""
    with Broker() as broker:
        mqtt = Pub(broker)
        unit["pub"].mqtt, unit["pub"].over_mqtt = mqtt, (L3, BATTERY)
        unit.update(broker=broker, connection=split(settings(broker))[0])
        put_resource(unit, MQTT, unit["connection"])
        wait_state(unit, "connected", MQTT_UP_S)
        try:
            yield unit
        finally:
            mqtt.close()


# --- MQTT disabled from the boot ------------------------------------------------------------------------------------

def test_scenario_http_alone_commands_the_current(unit):
    """"HTTP alone" and "An independent feed": the meter over HTTP gives its usual cap at the vehicle, with MQTT
    disabled since the boot; each member of a report keeps its own age."""
    assert get(unit)["enabled"] is False and "mqtt: connecting" not in emu_log(unit)
    _live(unit, HOUSE_W)
    s = state(unit)
    assert set(s["shedding"]["inputs"]) == {"grid_power"} and s["limits"]["binding"] == "load_shedding", brief(s)
    unit["relay"].wait("SC 12 V", 0)

    before = readings_of(unit)["grid_power_limit"]
    assert before is None
    unit["pub"].send(test_shedding.LIMIT, "8000.5")
    time.sleep(3)
    got = readings_of(unit)
    assert got["grid_power_limit"]["value_milli"] == 8_000_500 and not got["grid_power_limit"]["retained"], got
    assert got["grid_power_limit"]["age_ms"] >= 2900 > got["grid_power"]["age_ms"], got
    unit["pub"].send(test_shedding.LIMIT, LIMIT_W)


@pytest.mark.parametrize("scenario", [
    test_shedding.test_scenario_oven_switched_on, test_shedding.test_scenario_meter_stops_fallback_min,
    test_shedding.test_scenario_meter_stops_fallback_stop], ids=["house_step", "fallback_min", "fallback_stop"])
def test_scenario_same_timings_as_over_mqtt(unit, scenario, monkeypatch):
    """4.3: the scenarios of `test_shedding.py` with their own bounds: the `$SC` of a house step within 1000 ms, `$SC 6 V`
    or `$FS` within the refresh delay + 1000 ms of the last report. Their figures go to this file's artifacts."""
    monkeypatch.setattr(test_shedding, "_artifacts", _artifacts)
    scenario(unit)


def test_scenario_null_then_two_spaced_reports(unit):
    """"Lost grid feed": `$FS` within 1000 ms of a null, the reading says `unavailable`; one report does not end the
    fallback, a second one 5 s later does, and the charge resumes after the dwell."""
    relay, plant = unit["relay"], unit["plant"]
    _live(unit, HOUSE_W, fallback="stop")
    plant.stop()
    pace, sent_ms = Pace(unit), relay.ms(time.monotonic())
    unit["pub"].send(POWER, "null")
    fs_ms = relay.wait("FS", sent_ms, 10) - sent_ms
    _, s = wait_for(unit, lambda s: cap_of(s) == 0 and s["status"]["kind"] == "paused", "the pause", 10)
    assert readings_of(unit)["grid_power"]["error"] == "unavailable"
    assert (s["shedding"]["state"], s["shedding"]["reason"]) == ("fallback", "input_error"), s["shedding"]
    plant.tick()
    wait_for(unit, lambda s: _input(s)["status"] == "waiting", "the first report", 5)
    seen = samples(unit, 3)
    held = {(s["shedding"]["state"], _input(s)["status"]) for s in seen}
    assert held == {("fallback", "waiting")}, held
    wait_for(unit, lambda s: _input(s)["age_ms"] >= 5100, "5 s after the first report", 20, step_s=0.1)
    plant.tick()
    live_at, _ = wait_for(unit, lambda s: s["shedding"]["state"] == "active", "live after two reports", 5, step_s=0.1)
    plant.running = True
    dwell_ms = (relay.wait("FE", sent_ms, 60) - relay.ms(live_at)) * pace.ratio()
    _figures("null", {"fs_after_ms": round(fs_ms * pace.ratio()), "live_to_fe_ms": round(dwell_ms)})
    assert fs_ms * pace.ratio() <= 1500, fs_ms  # 1000 ms and the exchange
    assert 28_500 <= dwell_ms <= 40_000, dwell_ms
    assert [b for _, b in relay.run_frames(sent_ms)] == ["FS", "FE"]


def test_scenario_refused_reports_refresh_nothing(unit):
    """"HTTP limits", "No freshness extension", "Wrong source even for null": while the meter is silent, reports refused
    for their headers, their body or one of their members leave the reading and its age; the fallback comes on time."""
    relay, plant = unit["relay"], unit["plant"]
    _live(unit, HOUSE_W)
    plant.stop()
    pace, sent = Pace(unit), time.monotonic()
    since, watts = relay.ms(sent), plant.tick()
    bearer = {"Authorization": f"Bearer {unit['token']}"}
    good = b'{"grid_power_w":1}'

    def raw(body: bytes = good, host: str = STATION, **headers) -> tuple[int, dict | None]:
        status, _, doc = http_request(unit["port"], "POST", METER, host=host, headers={**JSON, **bearer, **headers}, body=body)
        return status, doc

    def all_refused() -> None:
        refused = {
            (403, "origin_rejected"): raw(Origin="http://evil.example"),
            (413, "body_too_large"): raw(good + b" " * 1024),
            (415, "unsupported_media_type"): raw(**{"Content-Type": "text/plain"}),
            (401, "unauthorized"): raw(Authorization=unit["auth"]["Authorization"]),
            (400, "invalid_body"): raw(b'{"grid_power_w":1,"grid_power_w":1}'),
            (422, "invalid_field"): raw(b'{"grid_power_w":1,"grid_voltage_v":null}'),
        }
        wrong = [(expected, answer) for expected, answer in refused.items() if code(answer) != expected]
        assert not wrong

    while not (got := [ms for ms, b in relay.commands(since) if b == "SC 6 V"]):
        assert time.monotonic() < sent + 30, brief(state(unit))
        all_refused()
        time.sleep(0.5)  # back to back they keep the guest busy, and esp-emu then runs at a fraction of the host's pace
    reading = readings_of(unit)["grid_power"]
    assert reading["value_milli"] == watts * 1000 and reading["age_ms"] >= 10_000, reading
    delay_ms = (got[0] - since) * pace.ratio()
    _figures("fallback under refused reports", {"sc6_after_last_accepted_ms": round(delay_ms)})
    assert 9500 <= delay_ms <= 11_500, delay_ms


def _store_meter(unit) -> None:
    sources(unit, ALONE)


def _store_and_back(unit) -> None:
    """HTTP to MQTT and back (the broker of the topic does not matter: MQTT is off)."""
    sources(unit, ("grid_power_limit",), grid_power_topic="nova/meter/other")
    sources(unit, ALONE)


def _store_car(unit) -> None:
    put_resource(unit, VEHICLE, CAR_SOURCES)


def _store_mqtt(unit) -> None:
    read_only = ("password_set", "certificate_set", "status")  # of the GET: a PUT that holds one is refused
    put_resource(unit, MQTT, {k: v for k, v in get(unit).items() if k not in read_only})


@pytest.mark.parametrize("path, change, expected", [
    pytest.param(METER, _store_meter, (409, "inputs_changed"), id="meter_measurements_stored"),
    pytest.param(METER, _store_and_back, (409, "inputs_changed"), id="meter_to_mqtt_and_back"),
    pytest.param(METER, _store_mqtt, (409, "inputs_changed"), id="meter_mqtt_stored"),
    pytest.param(METER, _store_car, (200, ""), id="meter_vehicle_stored"),
    pytest.param(CAR, _store_car, (409, "inputs_changed"), id="vehicle_vehicle_stored"),
    pytest.param(CAR, _store_meter, (409, "inputs_changed"), id="vehicle_measurements_stored"),
    pytest.param(METER, issue, (401, "unauthorized"), id="meter_token_replaced"),
    pytest.param(METER, revoke, (401, "unauthorized"), id="meter_token_revoked"),
])
def test_scenario_change_while_a_body_arrives(unit, path, change, expected):
    """"Source switch", "Vehicle settings stored during a meter report", "No stale authorization": the headers of a
    report are in, a real store ends, then its body does. Refused, it writes nothing; the next report is accepted."""
    unit["plant"].stop()
    if path == CAR:
        _store_car(unit)
        key, member, sent, after = "soc", "soc_pct", 61, 62

        def reading():
            status, doc = api(unit, "GET", VEHICLE, session=True)
            assert status == 200, doc
            return doc["readings"]["soc"]
    else:
        key, member, sent, after = "grid_power", "grid_power_w", 4321, 1234

        def reading():
            return readings_of(unit)["grid_power"]
    token = unit["token"]
    assert report(unit, {member: 50}, path) == OK
    held = HeldReport(unit, {member: sent}, path, token)
    change(unit)
    answer = held.finish()
    assert code(answer) == expected, (key, answer)
    got = reading()
    if expected[0] == 200:
        assert got["value_milli"] == sent * 1000, got
    else:
        # A store empties the readings; a change of the token leaves them.
        assert got is None if expected[0] == 409 else got["value_milli"] == 50_000, got
    if change is revoke:
        assert code(report(unit, {member: sent}, path, token)) == (401, "unauthorized")
        issue(unit)
    assert report(unit, {member: after}, path) == OK and reading()["value_milli"] == after * 1000


def _config_delay(unit, ms: int) -> None:
    assert http_request(unit["port"], "POST", "/debug/config-delay", headers=JSON,
                        body=json.dumps({"ms": ms}).encode())[0] == 200


def test_scenario_reports_until_a_requested_restart(unit):
    """"Restart requested" and "Restart under a lowered limit": a restart waits for its writes 5 s and more; for 4 s of
    them the reports go on, all accepted, and the charge stays at the cap of a dynamic limit of 8000 W. After the restart every reading is
    empty and the configured 9000 W apply; then 8000 W from the report that says so."""
    relay, plant = unit["relay"], unit["plant"]
    lowered = (8000 - HOUSE_W) // VOLTS * 1000  # 7 A
    _live(unit, HOUSE_W)
    unit["pub"].send(test_shedding.LIMIT, 8000)
    wait_for(unit, lambda s: cap_of(s) == lowered and s["limits"]["permitted_ma"] == lowered, "the lowered limit", 30)
    wait_confirmed(ChainEmu(unit))
    plant.stop()
    watts, banners, mark = HOUSE_W + VOLTS * 7, _banners(unit), relay.ms(time.monotonic())
    _config_delay(unit, 6000)
    time.sleep(1)  # held from the next snapshot on
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    asked, accepted, caps = time.monotonic(), 0, []
    # The observation that the restart waits for is held 5 s at least. Then nothing is sent: a report made while the chip
    # restarts could be answered by the new boot.
    while time.monotonic() - asked < 4:
        assert report(unit, {"grid_power_w": watts}) == OK
        accepted += 1
        caps.append(cap_of(state(unit)))
        time.sleep(0.3)
    assert _banners(unit) == banners, "restarted before the last report"
    _figures("reports during a restart", {"accepted": accepted})
    assert accepted >= 5 and set(caps) == {lowered}, (accepted, caps)
    assert not relay.run_frames(mark), relay.run_frames(mark)

    _after_boot(unit, banners)
    got = readings_of(unit)
    assert set(got.values()) == {None}, got
    s = state(unit)
    assert (s["shedding"]["state"], s["shedding"]["power_limit_w"]) == ("fallback", LIMIT_W), s["shedding"]
    plant.running = True
    wait_for(unit, lambda s: cap_of(s) == _cap(HOUSE_W) and s["limits"]["permitted_ma"] == _cap(HOUSE_W),
             "12 A under the configured limit", 90)
    unit["pub"].send(test_shedding.LIMIT, 8000)
    wait_for(unit, lambda s: cap_of(s) == lowered and s["shedding"]["power_limit_w"] == 8000, "the limit again", 5)


# --- the overrun signal (m5-overrun-signal, 6.3 and 6.4) ------------------------------------------------------------

SIGNAL_SCENARIOS = [test_shedding.test_scenario_signal_without_a_live_reading,
                    test_shedding.test_scenario_signal_with_a_meter_that_stops]


def _signal_over_http(unit, delay_s: int = test_shedding.DELAY_S) -> None:
    sources(unit, (*ALONE, "grid_overrun"), grid_overrun_delay_s=delay_s)


@pytest.mark.parametrize("scenario", SIGNAL_SCENARIOS, ids=["no_reading", "meter_stops"])
def test_scenario_signal_over_http_alone(unit, scenario, monkeypatch):
    """6.4: the signal and the meter over HTTP with MQTT disabled: the frames of `test_shedding.py`, at its times."""
    monkeypatch.setattr(test_shedding, "_artifacts", _artifacts)
    monkeypatch.setattr(test_shedding, "_use_signal", _signal_over_http)
    assert get(unit)["enabled"] is False
    scenario(unit)


def test_scenario_signal_null_over_http(unit):
    """6.3, "Source unavailable": null ends the signal before it acts, and no fallback applies."""
    relay, pub = unit["relay"], unit["pub"]
    _signal_over_http(unit)
    _live(unit, HOUSE_W)
    mark, on_ms = relay.ms(time.monotonic()), stats(unit)["uptime_ms"]
    pub.send(SIGNAL, "ON")
    wait_for(unit, lambda s: s["shedding"]["reason"] == "overrun_signal", "the signal", 5)
    pub.send(SIGNAL, "null")
    wait_for(unit, lambda s: s["shedding"]["reason"] is None, "the signal off", 5)
    assert readings_of(unit)["grid_overrun"]["error"] == "unavailable"
    wait_uptime(unit, on_ms + (test_shedding.DELAY_S + 3) * 1000)
    s = state(unit)
    assert s["shedding"]["state"] == "active" and cap_of(s) == _cap(HOUSE_W), brief(s)
    assert not [b for _, b in relay.commands(mark) if b.startswith("SC ") and b != "SC 12 V"], relay.commands(mark)
    sources(unit, ALONE, grid_overrun_delay_s=15)


# --- sources of both kinds ------------------------------------------------------------------------------------------

def _three_phases(unit, phases: int) -> None:
    status, doc = api(unit, "PUT", LIMITS, {"max_current_ma": EV_A * 1000, "phases": phases}, session=True, timeout=30)
    assert status == 200 and doc["phases"] == phases, (status, doc)


ON_PHASES = ("grid_power", "grid_current_l1", "grid_current_l2")
L3_TOPIC = {"grid_current_l3_topic": L3}


def test_scenario_mixed_phases_and_a_broker_lost(mixed):
    """"Another broker address", "Mixed phase sources", "One phase stops" and "No broker for one source": a store of the
    MQTT settings removes the dynamic limit; three currents, L1 and L2 over HTTP and L3 over MQTT, each needed. The
    broker lost, L3 alone goes stale and the fallback comes within the refresh delay + 1000 ms, while the HTTP inputs
    stay live; back, the charge follows again."""
    unit, relay, plant = mixed, mixed["relay"], mixed["plant"]
    put_shedding(unit, _shedding())
    unit["pub"].send(test_shedding.LIMIT, 8000)
    wait_for(unit, lambda s: s["shedding"]["power_limit_w"] == 8000, "the dynamic limit", 5)
    put_resource(unit, MQTT, unit["connection"])
    assert readings_of(unit)["grid_power_limit"] is None
    wait_for(unit, lambda s: s["shedding"]["power_limit_w"] == LIMIT_W, "the configured limit", 2)
    wait_state(unit, "connected", MQTT_UP_S)
    plant.stop()
    _three_phases(unit, 3)
    sources(unit, ON_PHASES, **L3_TOPIC)
    wait_state(unit, "connected", MQTT_UP_S)
    put_shedding(unit, _shedding(power_limit_w=None, current_limit_ma=20_000))
    plant.phases, plant.house_w = 3, 0
    without = set()  # the phases that send nothing
    plant.also = lambda amps: tuple((topic, amps + 8) for topic in (L1, L2, L3) if topic not in without)
    without.add(L3)
    plant.running = True
    _, s = wait_for(unit, lambda s: _input(s, "grid_current_l1").get("status") == "live"
                    and _input(s, "grid_current_l2").get("status") == "live", "L1 and L2 live", 30)
    assert s["shedding"]["state"] == "fallback" and _input(s, "grid_current_l3")["status"] == "waiting", s["shedding"]

    def follows(s) -> bool:
        return (s["shedding"]["state"] == "active" and cap_of(s) == 12_000 and s["limits"]["permitted_ma"] == 12_000
                and s["status"]["kind"] == "charging")

    without.clear()
    wait_for(unit, follows, "12 A on three mixed phases", 60)
    wait_until(lambda: sim_get(unit, "/api/evse/status")["actual_current"] == 12, timeout_s=15, what="12 A drawn")

    pace, mark = Pace(unit), relay.ms(time.monotonic())
    unit["broker"].stop()
    stopped = relay.ms(time.monotonic())
    lost = relay.wait("SC 6 V", mark, 30)
    figures = {"sc6_after_stop_asked_ms": round((lost - mark) * pace.ratio()),
               "sc6_after_stop_done_ms": round((lost - stopped) * pace.ratio())}
    _figures("broker lost", figures)
    # The last L3 is one period of 2 s older than the stop at most, and no later than its end.
    assert figures["sc6_after_stop_asked_ms"] >= 7000 and figures["sc6_after_stop_done_ms"] <= 11_500, figures
    wait_for(unit, lambda s: s["shedding"]["state"] == "fallback", "the fallback in the state", 5)
    seen = samples(unit, 12)
    for s in seen:
        assert (s["shedding"]["state"], s["shedding"]["reason"]) == ("fallback", "input_stale"), s["shedding"]
        assert [_input(s, f"grid_current_l{n}")["status"] for n in (1, 2, 3)] == ["live", "live", "stale"], s["shedding"]
        assert _input(s, "grid_current_l1")["age_ms"] < 4000, s["shedding"]
    unit["broker"].resume()
    wait_for(unit, follows, "12 A with the broker back", MQTT_UP_S + 60)
    assert not relay.run_frames(mark), relay.run_frames(mark)


def test_scenario_broker_lost_with_the_meter_over_http(mixed):
    """"No broker for one source": only the power limit is set, the grid power comes over HTTP: the broker goes and
    comes back, and neither the cap nor the state moves."""
    unit, relay, broker = mixed, mixed["relay"], mixed["broker"]
    _three_phases(unit, 1)
    _live(unit, HOUSE_W, fallback="stop")
    mark, seen = relay.ms(time.monotonic()), []
    broker.stop()
    seen += samples(unit, 12)
    assert get(unit)["status"]["state"] != "connected"
    broker.resume()
    wait_state(unit, "connected", MQTT_UP_S)
    seen += samples(unit, 5)
    assert all(s["shedding"]["state"] == "active" and cap_of(s) == _cap(HOUSE_W) and s["status"]["kind"] == "charging"
               and _input(s)["age_ms"] < 4000 for s in seen), [brief(s) for s in seen if cap_of(s) != _cap(HOUSE_W)][:3]
    assert not relay.run_frames(mark), relay.run_frames(mark)


def test_scenario_needed_phase_removed_then_back(mixed):
    """"Topic of a set limit removed during a charge", for the L3 input of a three-phase charger with the fallback `stop`:
    paused with `input_missing` while it has no source, then, over HTTP this time, one `$FE` once every needed input is
    live again and the dwell has passed."""
    unit, relay, plant = mixed, mixed["relay"], mixed["plant"]
    plant.stop()
    _three_phases(unit, 3)
    sources(unit, ON_PHASES, **L3_TOPIC)
    wait_state(unit, "connected", MQTT_UP_S)
    put_shedding(unit, _shedding(power_limit_w=None, current_limit_ma=20_000, fallback="stop"))
    plant.phases, plant.house_w = 3, 0
    # 11 A, which no state of before shows.
    plant.also = lambda amps: tuple((topic, amps + 9) for topic in (L1, L2, L3))
    plant.running = True
    wait_for(unit, lambda s: s["status"]["kind"] == "charging" and cap_of(s) == 11_000
             and s["limits"]["permitted_ma"] == 11_000 and _input(s, "grid_current_l3").get("status") == "live",
             "11 A on three phases", 90)

    plant.stop()
    mark = relay.ms(time.monotonic())
    sources(unit, ON_PHASES)
    plant.also = lambda amps: tuple((topic, amps + 8) for topic in (L1, L2))
    plant.running = True
    relay.wait("FS", mark, 10)
    # The state published just before the removal still shows the three inputs live.
    _, s = wait_for(unit, lambda s: _input(s, "grid_current_l3").get("status") == "missing"
                    and _input(s, "grid_current_l1").get("status") == "live"
                    and _input(s, "grid_current_l2").get("status") == "live", "L3 missing, L1 and L2 live again", 30)
    assert s["shedding"]["reason"] == "input_missing", s["shedding"]
    assert cap_of(s) == 0 and s["status"]["kind"] == "paused", brief(s)
    time.sleep(3)

    plant.stop()
    unit["pub"].over_mqtt = (BATTERY,)
    sources(unit, (*ON_PHASES, "grid_current_l3"))
    plant.also = lambda amps: tuple((topic, amps + 8) for topic in (L1, L2, L3))
    pace = Pace(unit)
    plant.running = True
    live_at, s = wait_for(unit, lambda s: s["shedding"]["state"] == "active", "every input live", 40, step_s=0.1)
    dwell_ms = (relay.wait("FE", mark, 90) - relay.ms(live_at)) * pace.ratio()
    _figures("phase removed then back", {"live_to_fe_ms": round(dwell_ms)})
    assert 28_500 <= dwell_ms <= 40_000, dwell_ms
    assert [b for _, b in relay.run_frames(mark)] == ["FS", "FE"], relay.run_frames(mark)
    plant.stop()
    _three_phases(unit, 1)


def test_scenario_signal_over_http_beside_a_meter_over_mqtt(mixed, monkeypatch):
    """6.4: the signal over HTTP, the grid power over MQTT: the meter stops, with the same frames at the same times."""
    unit, plant = mixed, mixed["plant"]
    plant.stop()
    _three_phases(unit, 1)
    plant.phases, plant.also = 1, None
    unit["pub"].over_mqtt = (POWER,)

    def use_signal(unit, delay_s: int = test_shedding.DELAY_S) -> None:
        sources(unit, ("grid_overrun",), grid_power_topic=POWER, grid_overrun_delay_s=delay_s)
        wait_state(unit, "connected", MQTT_UP_S)

    monkeypatch.setattr(test_shedding, "_artifacts", _artifacts)
    monkeypatch.setattr(test_shedding, "_use_signal", use_signal)
    try:
        test_shedding.test_scenario_signal_with_a_meter_that_stops(unit)
    finally:
        plant.stop()
        unit["pub"].over_mqtt = (BATTERY,)
        sources(unit, ALONE, grid_overrun_delay_s=15)


# --- solar ----------------------------------------------------------------------------------------------------------

def test_scenario_solar_with_mqtt_turned_off(mixed, monkeypatch):
    """"MQTT turned off with battery first", with the clouds before it. Grid power over HTTP and battery power over MQTT:
    the sun starts the charge at 9 A (10 less the reserve of battery first) after 60 s and the dwell. A silent meter gives
    6 A, the readings back do not end the hold (30 s, and that takes 60 s of sun), then the pause: one timer. The battery
    empties into the grid (+3300 W, the grid at -3000 W), then MQTT is disabled while the grid goes on exporting: no
    start for longer than one takes, the cap stays 0 A, `waiting_readings`."""
    monkeypatch.setattr(test_solar, "_artifacts", _artifacts)
    unit, relay, plant = mixed, mixed["relay"], mixed["plant"]
    plant.stop()
    _three_phases(unit, 1)
    put_shedding(unit, _shedding(enabled=False))
    sources(unit, ("grid_power",), battery_power_topic=BATTERY)
    wait_state(unit, "connected", MQTT_UP_S)
    battery = [0]

    def also(amps):
        return ((BATTERY, battery[0]),)

    plant.phases = 1
    test_solar._meter(unit, 1000, also=also)
    test_solar._put(unit, battery="battery_first")
    test_solar._mode(unit, "solar")
    test_solar._wait(unit, test_solar._paused_for_sun, "no sun yet", 60)
    time.sleep(12)  # the current of the charge before counts for 10 s
    since, pace = test_solar._meter(unit, -test_solar.SUN_W, also=also)
    test_solar._start(unit, since, pace, 9, "solar over HTTP")

    plant.stop()
    mark = relay.ms(time.monotonic())
    pace = Pace(unit)
    s = test_solar._wait(unit, lambda s: s["solar"]["state"] == "no_data", "the silent meter", 20)
    assert s["solar"]["reason"] == "input_stale" and test_solar._cap(s) == 6000, test_solar._brief(s)
    held = relay.wait("SC 6 V", mark, 5)
    plant.running = True
    s = test_solar._wait(unit, test_solar._charging(6, "holding"), "the sun back, the hold going on", 15)
    assert s["solar"]["reason"] is None and s["solar"]["grid_power_w"] < 0, test_solar._brief(s)
    test_solar._pause_after_hold(unit, held, pace, "silent meter over HTTP")

    battery[0] = 3300
    since, _ = test_solar._meter(unit, -3000, also=also)
    # A start takes 60 s of readings and the 30 s dwell.
    wait_for(unit, lambda s: (s["solar"]["grid_power_w"], s["solar"]["battery_power_w"]) == (-3000, 3300),
             "the battery emptying into the grid", 10)

    put_resource(unit, MQTT, {**unit["connection"], "enabled": False})
    test_solar._no_start(unit, since, 110)  # no `$FE` since the battery began to empty
    s = state(unit)
    assert s["solar"]["grid_power_w"] in (-3000, None) and s["solar"]["reason"] == "waiting_readings", test_solar._brief(s)
    reading = readings_of(unit)
    assert reading["grid_power"]["value_milli"] == -3_000_000 and reading["grid_power"]["age_ms"] < 4000, reading
    assert reading["battery_power"] is None, reading
