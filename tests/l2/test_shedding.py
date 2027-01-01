"""L2: load shedding on the full chain (change m2-load-shedding, group 5; spec `load-shedding`, design D2 to D7, D10):
`test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator), a
Mosquitto broker on the host and `shedding_support` (value publisher and house plant).

One unit serves every scenario, in file order: single-phase, 32 A, the vehicle in the simulator's direct mode (it draws
exactly what the pilot allows), 9000 W limit at the nominal 230 V. So a house load of h W leaves a cap of
(9000 - h) x 1000 / 230 mA, whatever the vehicle draws. Each scenario sets the settings and the plant it needs.

Oracles: `GET /api/v1/state`, the relay's frame log (`$SC`, `$FS`, `$FE` with their times) and, for durations, the
broker's receive time of the reading. Host durations are turned into guest (device) time with the pace of the window
(`Pace`, which fails outside 0.8 to 1.25 guest seconds per host second).

L2 evidence only: esp-emu's clock and network, a simulated controller and vehicle, Mosquitto in Docker. Real meters,
vehicle ramps and controller timing are L3 (group 9). Switched on as test_mqtt.py (NOVA_L2_MQTT=1). About 49 minutes,
7 of them for the saves of m2-measurements-page, 11 of them in the whole charge at the limit, 8 in the resets of
m2-pause-across-restart and 13 in the overrun signal (m5-overrun-signal, last in the file). Logs and `figures.txt` in
`artifacts/shedding/`.

The overrun signal scenarios use the shortest delay, 10 s, and judge at the relay: the simulator reports the car under
its boot lock too, unlike a real controller.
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

from console_support import api, emu_log, pytest_missing, relay_text, stats, stats_reset, try_state
from mqtt_support import (BASE, CLIENT_ID, MEASUREMENTS, MQTT, STACK_BOUND, TOPICS, Broker, StubBroker, get,
                          main_stack_high_water, measurements, nvs_args, put, put_resource, readings_of, settings,
                          status_of, wait_reading, wait_state)
from ota_chain import (NOTE_BOOT, NOTE_CHANGE, NOTE_WORDS, SWITCHING, ChainEmu, after_last_banner, control_frames,
                       is_nova_pause, last_note, login_token, nova_pause_until, post_json, relay_state, sim_state,
                       wait_confirmed, wait_lock_released)
from shedding_support import (L1, L2, L3, LIMIT, LIMIT_W, METER, POWER, SIGNAL, VOLT, VOLTS, Pace, Plant, Pub,
                              Relay, brief, cap_of, put_shedding, samples, sim_get, sim_post, wait_for, wait_uptime)
from test_http import http_request, wait_until
# test_ota's banner is the boot line alone: test_reset's also matches an upload's "switched to nova-esp32".
from test_ota import BANNER, curl_upload
from test_reset import REBOOT_WAIT_S, RESTART, chain_unit
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

LIMITS = "/api/v1/installer/limits"
EV_A = 32
ASLEEP = 254
MQTT_UP_S = 60  # the MQTT client after a boot or a broker restart, with its backoff
RESET_CAUSE = re.compile(r"reset cause: (\d+) ")  # 3 software (restart, panic), 7 the watchdog


def _image() -> Path:
    return Path(os.environ.get("NOVA_L2_IMAGE", ""))


def _artifacts() -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "shedding"


def _figures(name: str, figures: dict) -> None:
    line = f"5.x {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


@pytest.fixture(scope="module")
def unit():
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    shutil.rmtree(_artifacts(), ignore_errors=True)
    _artifacts().mkdir(parents=True)
    # Persistence: retained messages outlive the broker restart of the replay scenario.
    with Broker(persistence=True) as broker:
        args, secrets = nvs_args(broker)
        with chain_unit(_image(), _artifacts() / "chain", emu_timeout="7200s", limit_ma=EV_A * 1000,
                        nvs_args=(*args, "--mqtt-topic", f"grid_power_limit={LIMIT}"), secrets=secrets or None) as unit:
            sim_post(unit, "/api/ev/mode", {"direct_mode": True})
            sim_post(unit, "/api/ev/direct_current", {"amps": EV_A})
            pub = Pub(broker)
            plant = Plant(unit, pub)
            unit.update(broker=broker, pub=pub, plant=plant, relay=Relay(unit))
            try:
                yield unit
            finally:
                plant.close()
                pub.close()


# --- the unit in the state a scenario starts from ------------------------------------------------------------------

def _shedding(**over) -> dict:
    return {"enabled": True, "power_limit_w": LIMIT_W, "current_limit_ma": None, "refresh_delay_s": 10,
            "fallback": "min", "rise_filter_s": 0, **over}


def _put_mqtt(unit, **over) -> None:
    """New MQTT settings (a new session even when nothing changed). With MQTT enabled, returns once that session is
    subscribed, so a message published next is not lost (`wait_state`)."""
    doc = settings(unit["broker"], grid_power_limit_topic=LIMIT, **{"use_retained": False, **over})
    availability = f"{BASE}/availability"
    with unit["broker"].subscribe(availability) as sub:
        put(unit, doc)
        if not doc["enabled"]:
            return
        wait_until(lambda: any(m.payload == "online" and not m.retain for m in sub.since(0, availability)),
                   timeout_s=MQTT_UP_S, what="the new session's `online`", step_s=0.1)
    wait_state(unit, "connected", MQTT_UP_S)


def _cap(house_w: int, phases: int = 1) -> int:
    """In whole amperes, as the state gives it."""
    return (LIMIT_W - house_w) // (VOLTS * phases) * 1000


def _run_plant(unit, house_w: int, phases: int = 1) -> Plant:
    plant = unit["plant"]
    plant.house_w, plant.phases, plant.delay_s, plant.period_s = house_w, phases, 0.0, 2.0
    plant.topic, plant.retain, plant.also = POWER, False, None
    plant.running = True
    return plant


def _live(unit, house_w: int, phases: int = 1, **over) -> None:
    """Shedding active on the plant's readings, the vehicle charging steadily at what the house leaves."""
    before = try_state(unit)
    if before and before["status"].get("paused_by") == "user_pause":
        # Nothing below ends it. Ended here for the tests that follow; this one fails and says where it comes from.
        api(unit, "POST", "/api/v1/commands/resume", {})
        pytest.fail(f"the test before left a user pause: {brief(before)}")
    _run_plant(unit, house_w, phases)
    put_shedding(unit, _shedding(**over))
    cap = _cap(house_w, phases)
    amps = min(EV_A, cap // 1000)

    def settled(s):
        # The unit's own reading of the current, not only the simulator's: a report computed with a current the unit has
        # not read yet is taken for that much more house load (D4.1).
        measured = s["measurements"]["current_ma"]
        return (measured is not None and measured["value"] // 1000 == amps
                and s["shedding"]["state"] == "active" and s["status"]["kind"] == "charging"
                and (cap_of(s) == cap if amps < EV_A else (cap_of(s) or 0) >= EV_A * 1000)
                and s["limits"]["permitted_ma"] // 1000 == amps
                and sim_get(unit, "/api/evse/status")["actual_current"] == amps)

    wait_for(unit, settled, f"a steady charge at {amps} A under shedding", 120, step_s=0.5)


def _silent_and_paused(unit, **over) -> None:
    """The fallback `stop` holds: no reading for longer than the refresh delay, the charge paused by shedding."""
    unit["plant"].stop()
    put_shedding(unit, _shedding(fallback="stop", **over))
    wait_for(unit, lambda s: cap_of(s) == 0 and s["status"]["kind"] == "paused"
             and s["shedding"]["reason"] == "input_stale" and sim_state(ChainEmu(unit)) == ASLEEP,
             "a pause on stale data", 40)


def _banners(unit) -> int:
    return emu_log(unit).count(BANNER)


def _after_boot(unit, banners: int) -> None:
    wait_until(lambda: _banners(unit) > banners, timeout_s=REBOOT_WAIT_S + 150, what="the chip to restart", step_s=0.5)
    wait_until(lambda: try_state(unit), timeout_s=REBOOT_WAIT_S, what="the unit to answer again", step_s=0.5)


def _reset_with(unit, while_down=None) -> None:
    """A chip reset (Nova alone loses power, the controller charges on): `while_down()` runs with the chip held, so
    what it publishes reaches Nova only as the broker's retained replay."""
    wait_confirmed(ChainEmu(unit))  # a reset before the image mark would roll an update back
    banners = _banners(unit)
    assert _control(unit["emu_ctl"], "en low") == "ok", "esp-emu refused `en low`"
    if while_down:
        while_down()
    assert _control(unit["emu_ctl"], "en high") == "ok", "esp-emu refused `en high`"
    _after_boot(unit, banners)


def _wait_replay(unit, key: str, value_milli: int) -> None:
    wait_until(lambda: (r := readings_of(unit)[key]) and r["retained"] and r["value_milli"] == value_milli,
               timeout_s=MQTT_UP_S, what=f"the retained replay of {key}", step_s=0.3)


def _input(state: dict, name: str = "grid_power") -> dict:
    return state["shedding"]["inputs"].get(name) or {}


# --- 5.1 ------------------------------------------------------------------------------------------------------------

def test_scenario_publisher_and_plant_are_read_back(unit):
    """5.1: three values published on demand are read back in the installer measurements; a retained one is held by the
    broker; the plant's report is house + 230 V x the vehicle's current."""
    pub, plant = unit["pub"], unit["plant"]
    wait_state(unit, "connected", MQTT_UP_S)
    for topic, payload, key, milli in ((POWER, "1234", "grid_power", 1_234_000),
                                       (L1, "12.5", "grid_current_l1", 12_500),
                                       (VOLT, str(VOLTS), "grid_voltage", VOLTS * 1000)):
        pub.send(topic, payload)
        wait_reading(unit, key, lambda r: r is not None and r["value_milli"] == milli and not r["retained"])
    pub.send(L2, "7", retain=True)
    wait_until(lambda: unit["broker"].retained(L2, wait_s=1) == "7", timeout_s=20, what="the retained value")
    pub.clear_retained(L2)

    plant.house_w = 1000
    amps = sim_get(unit, "/api/evse/status")["actual_current"]
    watts = plant.tick()
    assert amps > 0 and watts == round(1000 + VOLTS * amps), (amps, watts)
    wait_reading(unit, "grid_power", lambda r: r is not None and r["value_milli"] == watts * 1000)


def test_scenario_settings_are_applied_without_a_restart(unit):
    """4.4 and "Meter feed stops, fallback min": shedding is off until stored; the stored settings act at once (cap,
    `$SC 6 V`, `installer.shedding_rev`, the needed input listed); the sixth topic's limit is used."""
    relay, plant = unit["relay"], unit["plant"]
    plant.stop()
    before = try_state(unit)
    assert before["shedding"]["state"] == "off" and cap_of(before) is None and before["shedding"]["inputs"] == {}, \
        brief(before)
    mark = relay.ms(time.monotonic())
    put_shedding(unit, _shedding(refresh_delay_s=5))
    _, s = wait_for(unit, lambda s: s["shedding"]["state"] == "fallback" and cap_of(s) == 6000, "the fallback", 15)
    assert s["installer"]["shedding_rev"] != before["installer"]["shedding_rev"], (before["installer"], s["installer"])
    assert set(s["shedding"]["inputs"]) == {"grid_power"}, s["shedding"]
    relay.wait("SC 6 V", mark, 10)

    _run_plant(unit, 0)
    sent = time.monotonic()
    unit["pub"].send(LIMIT, "4000")
    # The vehicle is still coming down to 6 A when the first readings arrive: the cap then climbs in steps, each one
    # after the readings taken during the previous ramp have left the 10 s EV current range (D4.1).
    at, s = wait_for(unit, lambda s: s["shedding"]["state"] == "active" and s["shedding"]["power_limit_w"] == 4000
                     and cap_of(s) == 4000 // VOLTS * 1000, "the dynamic limit", 120)
    _figures("4.4 limit after a fallback", {"cap_reached_after_s": round(at - sent)})
    assert s["limits"]["binding"] == "load_shedding", brief(s)
    unit["pub"].send(LIMIT, str(LIMIT_W))  # the last valid value is kept: the configured limit again


# --- 5.2, 5.3 -------------------------------------------------------------------------------------------------------

def test_scenario_oven_switched_on(unit):
    """5.2: at a steady 32 A the house takes 4400 W. The next frame is `$SC 20 V`, within 1000 ms of the reading plus
    one RAPI exchange."""
    relay, plant = unit["relay"], unit["plant"]
    pace = Pace(unit)
    _live(unit, 0)
    plant.stop()
    plant.house_w = 4400
    stats_reset(unit)  # the worst round trip of this step, not since the boot
    # Before the publication, so before Nova's receipt: the delay measured is at least the real one.
    sent_ms = relay.ms(time.monotonic())
    watts = plant.tick()
    assert watts == 4400 + VOLTS * EV_A, watts
    plant.running = True
    deadline = time.monotonic() + 15
    # `$SC 32 V` is the target already in force, sent again now and then.
    while not (sc := [(ms, b) for ms, b in relay.commands(sent_ms) if b.startswith("SC ") and b != "SC 32 V"]):
        assert time.monotonic() < deadline, "no lower `$SC` after the reading"
        time.sleep(0.1)
    at, body = sc[0]
    exchange_ms = stats(unit)["rapi"]["round_trip_worst_ms"]
    delay_ms = (at - sent_ms) * pace.ratio()
    _figures("5.2 step", {"sc_delay_ms": round(delay_ms), "rapi_round_trip_worst_ms": exchange_ms})
    assert body == "SC 20 V", sc[:3]
    assert delay_ms <= 1000 + exchange_ms, delay_ms
    _, s = wait_for(unit, lambda s: s["limits"]["permitted_ma"] == 20_000, "20 A permitted", 10)
    assert cap_of(s) == 20_000 and s["limits"]["binding"] == "load_shedding", brief(s)


def _silence(unit, frame: str, pace: Pace) -> tuple[float, float]:
    """The feed stops after one last report; returns the guest ms from just before it to `frame`, and that relay
    time."""
    relay, plant = unit["relay"], unit["plant"]
    plant.stop()
    stats_reset(unit)
    read_ms = relay.ms(time.monotonic())
    plant.tick()
    at = relay.wait(frame, read_ms, 40)
    delay_ms = (at - read_ms) * pace.ratio()
    bound = 10_000 + 1000 + stats(unit)["rapi"]["round_trip_worst_ms"]
    assert 9500 <= delay_ms <= bound, f"`${frame}` {delay_ms:.0f} ms after the last reading (bound {bound} ms)"
    return delay_ms, read_ms


def test_scenario_meter_stops_fallback_min(unit):
    """5.3: the feed stops while charging at 20 A, fallback `min`: 6 A within the refresh delay + 1000 ms."""
    _live(unit, 4400)
    pace = Pace(unit)
    delay_ms, read_ms = _silence(unit, "SC 6 V", pace)
    _figures("5.3 fallback min", {"sc6_after_last_reading_ms": round(delay_ms)})
    _, s = wait_for(unit, lambda s: cap_of(s) == 6000, "the fallback value", 5)
    shed = s["shedding"]
    assert (shed["state"], shed["fallback"], shed["reason"]) == ("fallback", "min", "input_stale"), shed
    assert _input(s)["status"] == "stale" and s["status"]["kind"] == "charging", brief(s)
    assert not unit["relay"].run_frames(read_ms), unit["relay"].run_frames(read_ms)


def test_scenario_meter_stops_fallback_stop(unit):
    """5.3: the same with `stop`: paused within the refresh delay + 1000 ms, `load_shedding` binding at 0 mA."""
    _live(unit, 4400, fallback="stop")
    pace = Pace(unit)
    delay_ms, _ = _silence(unit, "FS", pace)
    _figures("5.3 fallback stop", {"fs_after_last_reading_ms": round(delay_ms)})
    _, s = wait_for(unit, lambda s: s["status"]["kind"] == "paused", "the pause", 10)
    assert cap_of(s) == 0 and s["limits"]["binding"] == "load_shedding" and s["limits"]["permitted_ma"] == 0, brief(s)
    assert s["shedding"]["reason"] == "input_stale" and s["closed_gates"] == ["below_minimum"], brief(s)


# --- 5.4 ------------------------------------------------------------------------------------------------------------

def test_scenario_recovery_after_a_stop(unit):
    """5.4: after a stop, 3 messages within 200 ms leave the input waiting; two readings 5 s apart lift the fallback at
    the fresh cap, without the 300 s rise filter; the resume waits the 30 s dwell; a later rise waits for the filter."""
    pub, plant, relay = unit["pub"], unit["plant"], unit["relay"]
    _silent_and_paused(unit, rise_filter_s=300)
    mark = relay.ms(time.monotonic())
    with unit["broker"].subscribe(METER) as meter:
        sent = meter.mark()
        for watts in (1, 2, 3):
            pub.send(POWER, watts)
        first, last = (meter.wait(POWER, w, mark=sent, timeout_s=10) for w in ("1", "3"))
        burst_ms = (last.at - first.at) * 1000
    assert burst_ms < 200, burst_ms
    wait_for(unit, lambda s: _input(s).get("value_milli") == 3000, "the burst's last value", 10)
    seen = samples(unit, 3)
    assert all(_input(s)["status"] == "waiting" and s["shedding"]["state"] == "fallback" and cap_of(s) == 0
               for s in seen), [brief(s) for s in seen][-3:]
    wait_for(unit, lambda s: _input(s)["status"] == "stale", "the burst gone stale", 30)

    plant.house_w = 5000
    pace = Pace(unit)
    assert plant.tick() == 5000, "the paused vehicle draws nothing"
    # 5 s apart on the device's clock: the age of the first one, as the unit counts it.
    _, s = wait_for(unit, lambda s: _input(s).get("value_milli") == 5_000_000 and _input(s)["age_ms"] < 2000,
                    "the first reading", 10)
    first_ms = stats(unit)["uptime_ms"] - _input(s)["age_ms"]
    # A reading about 2 s after the first: not yet 5 s apart, so a span of 0 or 1 s would end the fallback here.
    wait_uptime(unit, first_ms + 2000)
    plant.house_w = 5010
    plant.tick()
    wait_for(unit, lambda s: _input(s).get("value_milli") == 5_010_000, "the reading 2 s later", 10)
    seen = samples(unit, 1.5)
    assert all(_input(s)["status"] == "waiting" and s["shedding"]["state"] == "fallback" and cap_of(s) == 0
               for s in seen), [brief(s) for s in seen][-3:]
    plant.house_w = 5000
    wait_uptime(unit, first_ms + 5100)
    s = try_state(unit)
    assert s and _input(s)["status"] == "waiting" and cap_of(s) == 0, s and brief(s)
    second = time.monotonic()
    plant.tick()
    live_at, s = wait_for(unit, lambda s: s["shedding"]["state"] == "active", "live after two readings", 5, step_s=0.1)
    assert cap_of(s) == _cap(5000), f"the restart waited for the filter: {brief(s)}"
    # No resume time here: the simulator reports no vehicle asleep. The `$FE` below gives the dwell.
    assert s["closed_gates"] == [] and is_nova_pause(s["status"]), brief(s)

    plant.running = True
    fe = relay.wait("FE", mark, 90)
    dwell_ms = (fe - relay.ms(second)) * pace.ratio()
    assert 29_500 <= dwell_ms <= 36_000, f"`$FE` {dwell_ms:.0f} ms after the second reading"
    assert len([b for _, b in relay.run_frames(mark) if b == "FE"]) == 1, relay.run_frames(mark)
    relay.wait("SC 17 V", mark, 20)
    wait_for(unit, lambda s: s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] // 1000 == 17,
             "17 A again", 30)

    # A later rise waits for the filter, then for a reading (the plant's come every 2 s): with the house gone, 39 A
    # would be allowed.
    plant.house_w = 0
    wait_for(unit, lambda s: _input(s)["value_milli"] == VOLTS * 17 * 1000, "the lower grid power", 10)
    seen = samples(unit, 15)
    assert {cap_of(s) for s in seen} == {_cap(5000)}, {cap_of(s) for s in seen}
    pace = Pace(unit)
    put_at = time.monotonic()
    put_shedding(unit, _shedding(fallback="stop", rise_filter_s=20))  # a change of W restarts the filter
    rose_at, s = wait_for(unit, lambda s: (cap_of(s) or 0) > _cap(5000), "the rise", 40)
    rise_ms = (rose_at - put_at) * 1000 * pace.ratio()
    _figures("5.4 recovery", {"burst_ms": round(burst_ms), "fe_after_second_reading_ms": round(dwell_ms),
                              "live_after_second_reading_ms": round((live_at - second) * 1000),
                              "rise_after_w20_ms": round(rise_ms)})
    # The first reading after 20 to 22.5 s, so 24.5 s at the latest, and 3.5 s for the PUT and the polling.
    assert 19_500 <= rise_ms <= 28_000, rise_ms
    assert cap_of(s) == _cap(0), brief(s)
    relay.wait("SC 32 V", mark, 10)


# --- 5.6 ------------------------------------------------------------------------------------------------------------

def test_scenario_topic_changed_during_a_charge(unit):
    """5.6 (S4): new MQTT settings put every input back to waiting; the old topic no longer counts; two fresh readings
    on the new one bring the cap back."""
    relay, plant = unit["relay"], unit["plant"]
    _live(unit, 6240)  # 12 A
    moved = POWER + "_moved"
    mark = relay.ms(time.monotonic())
    _put_mqtt(unit, grid_power_topic=moved)
    _, s = wait_for(unit, lambda s: s["shedding"]["state"] == "fallback", "the fallback after the PUT", 5)
    assert s["shedding"]["reason"] == "waiting_readings" and _input(s)["status"] == "waiting", brief(s)
    assert _input(s)["value_milli"] is None and cap_of(s) == 6000, brief(s)
    relay.wait("SC 6 V", mark, 10)
    seen = samples(unit, 8)  # the plant still reports on the old topic
    assert all(_input(s)["value_milli"] is None and _input(s)["status"] == "waiting" and cap_of(s) == 6000
               for s in seen), [brief(s) for s in seen][-3:]

    plant.topic = moved
    _, s = wait_for(unit, lambda s: _input(s)["value_milli"] is not None, "the first reading on the new topic", 10)
    assert _input(s)["status"] == "waiting" and cap_of(s) == 6000, brief(s)
    wait_for(unit, lambda s: s["shedding"]["state"] == "active" and cap_of(s) == _cap(6240), "the cap back", 40)
    relay.wait("SC 12 V", mark, 10)
    _put_mqtt(unit)
    plant.topic = POWER


# --- m2-measurements-page 4.2: a save on either page -----------------------------------------------------------------

# What each page stores (`PUT installer/mqtt`, `PUT installer/measurements`); a password that is absent is kept.
PAGES = {"mqtt": (MQTT, get, ("enabled", "host", "port", "protocol", "client_id", "user", "base_topic", "password_set")),
         "measurements": (MEASUREMENTS, measurements,
                          ("grid_power_topic", "grid_current_l1_topic", "grid_current_l2_topic",
                           "grid_current_l3_topic", "grid_voltage_topic", "grid_power_limit_topic", "use_retained"))}


def _stored(unit, page: str) -> dict:
    """What `page` stores now (`password_set` stands for the password, which no PUT takes back)."""
    _, read, fields = PAGES[page]
    doc = read(unit)
    return {k: doc[k] for k in fields}


def _save(unit, page: str, **over) -> dict:
    """The save of one page (`over` changes fields of it). Returns the readings at the 200, once the new session is
    subscribed."""
    body = {k: v for k, v in {**_stored(unit, page), **over}.items() if k != "password_set"}
    availability = f"{BASE}/availability"
    with unit["broker"].subscribe(availability) as sub:
        answer = put_resource(unit, PAGES[page][0], body)
        readings = answer["readings"] if page == "measurements" else readings_of(unit)
        wait_until(lambda: any(m.payload == "online" and not m.retain for m in sub.since(0, availability)),
                   timeout_s=MQTT_UP_S, what="the new session's `online`", step_s=0.1)
    wait_state(unit, "connected", MQTT_UP_S)
    return readings


def _two_readings(unit, held_cap: int) -> None:
    """Two plant reports 5 s apart on the unit's clock. The cap stays `held_cap` until the second, then the input is
    live."""
    plant = unit["plant"]
    plant.tick()
    _, s = wait_for(unit, lambda s: _input(s).get("value_milli") is not None, "the first new reading", 10)
    first_ms = stats(unit)["uptime_ms"] - _input(s)["age_ms"]
    assert _input(s)["status"] == "waiting" and cap_of(s) == held_cap, brief(s)
    wait_uptime(unit, first_ms + 5100)
    s = try_state(unit)
    assert s and _input(s)["status"] == "waiting" and cap_of(s) == held_cap, s and brief(s)
    plant.tick()
    wait_for(unit, lambda s: s["shedding"]["state"] == "active", "live after two new readings", 5, step_s=0.1)


@pytest.mark.parametrize("page", ["mqtt", "measurements"])
@pytest.mark.parametrize("fallback,held_ma", [("stop", 0), ("min", 6000)])
def test_scenario_save_during_a_charge(unit, page, fallback, held_ma):
    """INV4: at 32 A under a cap of 39 A, a save of `page` empties every reading at its 200; the fallback holds until two
    new readings, then the charge comes back. The refresh delay is 60 s and the meter is silent from before the save,
    so a reading that survived it would keep the cap at 39 A all along."""
    relay, plant = unit["relay"], unit["plant"]
    _live(unit, 0, fallback=fallback, refresh_delay_s=60)
    plant.stop()
    assert _stored(unit, "measurements")["use_retained"] is False
    mark = relay.ms(time.monotonic())
    readings = _save(unit, page)
    assert readings and all(r is None for r in readings.values()), readings
    _, s = wait_for(unit, lambda s: s["shedding"]["state"] == "fallback", "the fallback after the save", 5)
    assert s["shedding"]["reason"] == "waiting_readings" and cap_of(s) == held_ma, brief(s)
    # What the controller is told, and what the vehicle draws.
    held_from = relay.wait("FS" if fallback == "stop" else "SC 6 V", mark, 15)
    wait_for(unit, lambda s: sim_get(unit, "/api/evse/status")["actual_current"] == held_ma // 1000,
             f"the vehicle at {held_ma // 1000} A", 30)
    seen = samples(unit, 5)
    assert all(cap_of(s) == held_ma for s in seen), [brief(s) for s in seen][-3:]
    held_until = relay.ms(time.monotonic())  # before the first new reading is published
    _two_readings(unit, held_ma)
    raised = [b for ms, b in relay.commands(held_from, held_until)
              if b == "FE" or (b.startswith("SC ") and int(b.split()[1]) > 6)]
    assert not raised, f"the controller was told more before two new readings: {raised}"
    plant.running = True
    if fallback == "stop":
        relay.wait("FE", held_from, 90)
    wait_for(unit, lambda s: s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] >= EV_A * 1000
             and sim_get(unit, "/api/evse/status")["actual_current"] == EV_A, "32 A again", 150)


@pytest.mark.parametrize("page,retain", [("measurements", False), ("mqtt", True)], ids=["live", "retained"])
def test_scenario_received_limit_and_a_save(unit, page, retain):
    """4000 W received under 9000 W configured, then a save. The limit is forgotten: sent live, the configured one
    applies until it is sent again; sent retained, it comes back with the subscription, "use retained values" off."""
    pub, plant, relay = unit["pub"], unit["plant"], unit["relay"]
    received = 4000 // VOLTS * 1000

    def limited(s):
        return s["shedding"]["power_limit_w"] == 4000 and cap_of(s) == received and s["status"]["kind"] == "charging"

    try:
        _live(unit, 0, refresh_delay_s=60)
        assert _stored(unit, "measurements")["use_retained"] is False
        pub.send(LIMIT, "4000", retain)
        wait_for(unit, limited, "the received limit", 120)
        plant.stop()
        mark = relay.ms(time.monotonic())
        readings = _save(unit, page)
        # A retained limit may be back already when the MQTT page's answer is read after its 200.
        assert all(r is None for k, r in readings.items() if not (retain and k == "grid_power_limit")), readings
        _, s = wait_for(unit, lambda s: s["shedding"]["state"] == "fallback", "the fallback after the save", 5)
        assert cap_of(s) == 6000, brief(s)
        relay.wait("SC 6 V", mark, 15)
        if retain:
            _wait_replay(unit, "grid_power_limit", 4_000_000)
        else:
            assert readings_of(unit)["grid_power_limit"] is None
        _two_readings(unit, 6000)
        plant.running = True
        if retain:
            wait_for(unit, limited, "the retained limit again", 120)
            seen = samples(unit, 5)
            assert all(cap_of(s) == received for s in seen), [brief(s) for s in seen][-3:]
        else:
            _, s = wait_for(unit, lambda s: (cap_of(s) or 0) >= EV_A * 1000, "the configured limit", 150)
            assert s["shedding"]["power_limit_w"] == LIMIT_W and readings_of(unit)["grid_power_limit"] is None, brief(s)
            pub.send(LIMIT, "4000")
            wait_for(unit, limited, "the limit sent again", 60)
    finally:
        pub.clear_retained(LIMIT)
        _put_mqtt(unit)  # drops the received limit


def test_scenario_each_page_leaves_the_other_after_a_restart(unit):
    """INV1: a change saved on one page leaves what the other stores as it was, before and after a restart."""
    try:
        topics = _stored(unit, "measurements")
        _save(unit, "mqtt", client_id=f"{CLIENT_ID}-b")
        assert _stored(unit, "measurements") == topics
        connection = _stored(unit, "mqtt")
        assert connection["client_id"] == f"{CLIENT_ID}-b"
        _save(unit, "measurements", use_retained=True)
        assert _stored(unit, "mqtt") == connection
        _reset_with(unit)
        wait_state(unit, "connected", MQTT_UP_S)
        assert _stored(unit, "mqtt") == connection
        assert _stored(unit, "measurements") == {**topics, "use_retained": True}
    finally:
        _put_mqtt(unit)


def test_scenario_three_phase_house_step(unit):
    """Three phases (D4.2, `n`): the headroom is shared by them. 9000 W leave 13 A; the house takes 2070 W and the
    charge goes on at 10 A. With the phase count wrong the same report would leave 4 A and pause."""
    relay, plant = unit["relay"], unit["plant"]
    _put_limits(unit, 3)
    try:
        _live(unit, 0, phases=3)
        plant.stop()
        plant.house_w = 2070
        mark = relay.ms(time.monotonic())
        assert plant.tick() == 2070 + VOLTS * 3 * 13
        plant.running = True
        relay.wait("SC 10 V", mark, 10)
        _, s = wait_for(unit, lambda s: cap_of(s) == _cap(2070, 3) and s["limits"]["permitted_ma"] // 1000 == 10
                        and sim_get(unit, "/api/evse/status")["actual_current"] == 10, "10 A on three phases", 60)
        assert s["status"]["kind"] == "charging" and s["limits"]["binding"] == "load_shedding", brief(s)
        assert not relay.run_frames(mark), relay.run_frames(mark)
    finally:
        plant.stop()
        plant.phases = 1
        _put_limits(unit, 1)


# --- 5.5 ------------------------------------------------------------------------------------------------------------

def test_scenario_controller_reboot_leaves_shedding_alone(unit):
    """5.5: a controller reboot under a shedding cap: the cap, the state and the run state do not change."""
    relay = unit["relay"]
    _live(unit, 6240, fallback="stop")
    mark = relay.ms(time.monotonic())
    assert _control(unit["relay_ctl"], "reboot nolock") == "ok"
    seen = samples(unit, 15)
    assert all(s["shedding"]["state"] == "active" and cap_of(s) == _cap(6240) for s in seen), \
        [brief(s) for s in seen if cap_of(s) != _cap(6240)][:3]
    assert any(b == "GV" for _, b in relay.commands(mark)), "Nova did not resync: the reboot was not seen"
    assert not relay.run_frames(mark), relay.run_frames(mark)
    wait_for(unit, lambda s: s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] == _cap(6240),
             "12 A after the reboot", 15)


class _Watch:
    """The state every 0.5 s in a thread, over a step that blocks (a broker restart)."""

    def __init__(self, unit):
        self.unit, self.seen, self._halt = unit, [], threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)
        self._thread.start()

    def _run(self) -> None:
        while not self._halt.wait(0.5):
            if s := try_state(self.unit):
                self.seen.append(s)

    def finish(self) -> list[dict]:
        self._halt.set()
        self._thread.join(timeout=30)
        return self.seen


def _sessions(broker: Broker) -> int:
    return sum(f" as {CLIENT_ID} " in line for _, line in broker.connections())


def test_scenario_broker_restart_within_the_refresh_delay(unit):
    """5.5: the broker restarts and Nova reconnects within the refresh delay: no fallback, the same cap."""
    relay, broker = unit["relay"], unit["broker"]
    _live(unit, 6240, fallback="stop", refresh_delay_s=60)
    mark, sessions = relay.ms(time.monotonic()), _sessions(broker)
    watch = _Watch(unit)
    start = time.monotonic()
    broker.stop()
    wait_until(lambda: status_of(unit)["state"] != "connected", timeout_s=40, what="Nova sees the broker gone",
               step_s=0.3)
    # Longer than the 2 s between two reports, however fast Nova comes back.
    wait_for(unit, lambda s: _input(s)["age_ms"] > 3000, "a missed report", 15)
    broker.resume()
    wait_until(lambda: _sessions(broker) > sessions, timeout_s=MQTT_UP_S, what="Nova's new session", step_s=0.5)
    back = time.monotonic()
    wait_for(unit, lambda s: _input(s)["age_ms"] < (time.monotonic() - back) * 800, "a reading after the restart", 30)
    seen = watch.finish()
    _figures("5.5 broker restart", {"outage_s": round(back - start, 1), "states": len(seen),
                                    "oldest_reading_ms": max(_input(s)["age_ms"] for s in seen)})
    assert max(_input(s)["age_ms"] for s in seen) > 2500, "the feed was never interrupted"
    assert all(s["shedding"]["state"] == "active" and cap_of(s) == _cap(6240) and s["status"]["kind"] == "charging"
               for s in seen), [brief(s) for s in seen if s["shedding"]["state"] != "active"][:3]
    assert not relay.run_frames(mark), relay.run_frames(mark)


def test_scenario_restart_while_charging(unit):
    """5.5 and S5: Nova restarts during a shedding charge: fallback from the boot (the charge is paused), then N1, the
    dwell and one `$FE`; the stored settings and the topics configured at boot act from the first state."""
    relay = unit["relay"]
    stored = _shedding(fallback="stop")
    plant = unit["plant"]
    _live(unit, 6240, fallback="stop")
    wait_confirmed(ChainEmu(unit))
    plant.stop()  # no reading for the new boot until the test sends one
    mark, banners = relay.ms(time.monotonic()), _banners(unit)
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    _after_boot(unit, banners)
    pace = Pace(unit)
    wait_state(unit, "connected", MQTT_UP_S)
    _, first = wait_for(unit, lambda s: True, "the first state", 10)
    assert (first["shedding"]["state"], first["shedding"]["reason"]) == ("fallback", "waiting_readings"), brief(first)
    assert cap_of(first) == 0 and set(first["shedding"]["inputs"]) == {"grid_power"}, brief(first)
    plant.tick()
    _, s = wait_for(unit, lambda s: _input(s).get("value_milli") is not None, "the first reading", 10)
    assert _input(s)["status"] == "waiting" and s["shedding"]["state"] == "fallback" and cap_of(s) == 0, brief(s)
    wait_for(unit, lambda s: _input(s)["age_ms"] >= 5100, "5 s after the first reading", 20, step_s=0.1)
    plant.tick()
    live_at, s = wait_for(unit, lambda s: s["shedding"]["state"] == "active", "live after two readings", 5, step_s=0.1)
    plant.running = True
    assert cap_of(s) == _cap(6240), brief(s)
    fe = relay.wait("FE", mark, 90)
    frames = relay.run_frames(mark)
    assert [b for _, b in frames] == ["FS", "FE"], frames
    fs = frames[0][0]
    dwell_ms = (fe - relay.ms(live_at)) * pace.ratio()
    _figures("5.5 restart while charging", {"fs_to_fe_ms": fe - fs, "live_to_fe_ms": round(dwell_ms)})
    assert 28_500 <= dwell_ms <= 40_000, dwell_ms
    wait_for(unit, lambda s: s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] == _cap(6240),
             "12 A again", 30)
    status, doc = api(unit, "GET", "/api/v1/installer/shedding", session=True)
    assert (status, doc) == (200, stored), (status, doc)


# --- m2-pause-across-restart 5.1, 5.2 --------------------------------------------------------------------------------
# A reset during a shedding stop. Before the update below: the unit still runs the entry 1 of a freshly flashed one.

def _noted_stop(unit) -> None:
    """A stop for stale data, its note set: the boot lock released first (design D2 rule 4)."""
    _live(unit, 6240, fallback="stop")
    wait_lock_released(ChainEmu(unit))
    wait_confirmed(ChainEmu(unit))
    _silent_and_paused(unit)
    wait_until(lambda: last_note(after_last_banner(ChainEmu(unit))) == "1", timeout_s=20, what="the note set",
               step_s=0.5)


def _hook(unit, path: str, body: dict | None = None) -> None:
    try:
        status, _, doc = post_json(ChainEmu(unit), path, body or {})
        assert status == 200, (path, status, doc)
    except (OSError, http.client.HTTPException):
        pass  # a panic in the HTTP task takes the answer with it


def _installer_restart(unit) -> None:
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)


@pytest.mark.parametrize("reset, cause", [
    pytest.param(_installer_restart, "3", id="installer_restart"),
    pytest.param(lambda unit: _hook(unit, "/debug/panic"), "3", id="panic_core0"),
    pytest.param(lambda unit: _hook(unit, "/debug/panic", {"on": "control"}), "3", id="panic_control"),
    pytest.param(lambda unit: _hook(unit, "/debug/hang"), "7", id="hang_control"),
])
def test_scenario_reset_during_a_shedding_stop(unit, request, reset, cause):
    """5.1: a reset during a stop: the new boot finds the note of entry 1 and takes the pause over: paused by Nova at
    every state read, then, with nobody asking, one `$FE` after two live readings and the dwell, 30 s after the start at
    the earliest. Its own `$FS` confirmed, it notes the pause again."""
    relay, plant = unit["relay"], unit["plant"]
    _noted_stop(unit)
    start, banners, mark = len(emu_log(unit)), _banners(unit), relay.ms(time.monotonic())
    reset(unit)
    _after_boot(unit, banners)
    pace = Pace(unit)
    _, first = wait_for(unit, lambda s: s["status"]["kind"] != "unknown", "the first status", 60)
    assert first["status"]["kind"] == "paused" and first["status"]["paused_by"] != "user_pause", first["status"]
    assert first["shedding"]["state"] == "fallback" and cap_of(first) == 0, brief(first)
    _run_plant(unit, 6240)
    seen = nova_pause_until(ChainEmu(unit), lambda: any(b == "FE" for _, b in relay.commands(mark)), "Nova's `$FE`")
    live_at = next((at for at, s in seen if s["shedding"]["state"] == "active"), None)
    assert live_at, "no live state before the `$FE`"
    dwell_ms = (relay.wait("FE", mark) - relay.ms(live_at)) * pace.ratio()
    boot = after_last_banner(ChainEmu(unit))
    words = NOTE_WORDS.findall(emu_log(unit)[start:])
    assert words == ["1"] and NOTE_BOOT.search(boot).group(2) == "valid", (words, NOTE_BOOT.search(boot))
    assert RESET_CAUSE.search(boot).group(1) == cause, RESET_CAUSE.search(boot).group(0)
    console, wire = control_frames(boot), [b for _, b in relay.run_frames(mark)]
    fe_ms = next(ms for ms, b in console if b == "FE")
    noted = NOTE_CHANGE.search(boot)
    _figures(f"m2-pause 5.1 {request.node.callspec.id}",
             {"words": words, "frames": console, "live_to_fe_ms": round(dwell_ms), "noted_again_at_ms": int(noted.group(1)),
              "states_read": len(seen)})
    assert wire.count("FE") == 1 and wire[-1] == "FE" and set(wire) <= {"FS", "FE", "SB"}, wire
    assert fe_ms >= 30_000 and 28_500 <= dwell_ms <= 40_000, (fe_ms, dwell_ms)
    assert noted.groups()[1:] == ("control", "1") and int(noted.group(1)) < fe_ms, noted.group(0)
    wait_for(unit, lambda s: s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] == _cap(6240),
             "12 A again", 30)
    assert plant.running


@pytest.mark.parametrize("case", ["pause_then_panic", "hung_then_off"])
def test_scenario_reset_without_a_note(unit, case):
    """5.2: the same stop, but no note at the reset: the sleeping controller is held as a user pause, no `$FE` within 60 s of
    the start although the readings are live, and a Resume ends it.
    - `pause_then_panic`: a pause command answered 200, then a panic;
    - `hung_then_off`: the control loop hung, then mode Off (504), then the watchdog: only the network side can clear."""
    relay, emu = unit["relay"], ChainEmu(unit)
    _noted_stop(unit)
    start, banners, mark = len(emu_log(unit)), _banners(unit), relay.ms(time.monotonic())
    cause = "3"
    if case == "pause_then_panic":
        status, _, doc = post_json(emu, "/api/v1/commands/pause", {})
        assert status == 200, (status, doc)
        _hook(unit, "/debug/panic")
    else:
        cause = "7"
        _hook(unit, "/debug/hang")
        wait_until(lambda: "control: test hook, hanging" in emu_log(unit)[start:], timeout_s=20, what="the hang")
        status, _, doc = post_json(emu, "/api/v1/commands/mode", {"mode": "off"})
        assert status == 504, (status, doc)
    _after_boot(unit, banners)
    before = emu_log(unit)[start:]
    before = before[:before.find(BANNER)]
    assert last_note(before) == "clear", NOTE_CHANGE.findall(before)
    _run_plant(unit, 6240)
    wait_uptime(unit, 60_000, step_s=1.0)
    boot = after_last_banner(emu)
    words = NOTE_WORDS.findall(emu_log(unit)[start:])
    assert words == ["none"] and NOTE_BOOT.search(boot).group(2) == "none", (words, NOTE_BOOT.search(boot))
    assert RESET_CAUSE.search(boot).group(1) == cause, RESET_CAUSE.search(boot).group(0)
    assert not {"FE", "SB"} & {b for _, b in control_frames(boot)}, control_frames(boot)
    assert not {"FE", "SB"} & {b for _, b in relay.run_frames(mark)}, relay.run_frames(mark)
    s = try_state(unit)
    # Every gate open: only the user pause holds the charge.
    assert s["status"]["paused_by"] == "user_pause" and s["closed_gates"] == [], brief(s)
    assert s["shedding"]["state"] == "active" and sim_state(emu) == ASLEEP, brief(s)
    _figures(f"m2-pause 5.2 {case}",
             {"words": words, "frames": control_frames(boot), "mode": s["mode"],
              "note_changes_before": [f"{m[1]} {m[2] or 'clear'}" for m in NOTE_CHANGE.findall(before)]})
    assert s["mode"] == "normal", "the Off the hung control loop never applied was stored"
    status, _, doc = post_json(emu, "/api/v1/commands/resume", {})
    assert status == 200, (status, doc)
    wait_for(unit, lambda s: s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] == _cap(6240),
             "12 A after the Resume", 60)


def test_scenario_boot_lock_released_during_a_shedding_stop(unit):
    """`charge-control` "Nova releases the boot lock during every pause": the controller reboots during the stop and comes
    back awake and locked. Nova pauses it again, then releases the lock with the gate still closed, wakes nothing, and
    notes its pause again. The `$AB` is lost: Nova only sees the lock flag. So are the `$AT` of the wake: a real controller
    sends none before its lock is released, and Nova's pause would then sometimes leave before it handles the reboot."""
    relay, emu = unit["relay"], ChainEmu(unit)
    _noted_stop(unit)
    start, mark = len(emu_log(unit)), relay.ms(time.monotonic())
    assert _control(unit["relay_ctl"], "cut 1") == "ok"
    assert _control(unit["relay_ctl"], "reboot lock no-ab") == "ok"
    sim_post(unit, "/api/evse/enable")
    relay.wait("FS", mark, 20)
    wait_lock_released(emu)
    wait_until(lambda: last_note(emu_log(unit)[start:]) == "1", timeout_s=20, what="the note set again", step_s=0.5)
    s, frames = try_state(unit), [b for _, b in relay.commands(mark)]
    assert s["status"]["paused_by"] == "gate" and cap_of(s) == 0 and sim_state(emu) == ASLEEP, brief(s)
    assert "FE" not in frames and frames.index("FS") < frames.index("SB"), frames


def test_scenario_update_during_a_shedding_stop(unit):
    """5.5, D7 and "Update during a shedding pause": the pause is still Nova's after the update, and the charge resumes
    by itself with one `$FE` after the dwell."""
    relay, plant = unit["relay"], unit["plant"]
    _live(unit, 6240, fallback="stop")
    wait_lock_released(ChainEmu(unit))  # no note under the boot lock (m2-pause-across-restart D2)
    _silent_and_paused(unit)
    emu = ChainEmu(unit)
    wait_confirmed(emu)
    start = len(emu_log(unit))
    app = _image().with_name(_image().name.replace(".merged.bin", ".bin"))
    assert app.is_file(), app
    banners = _banners(unit)
    result = curl_upload(emu, app, unit["workdir"], token=login_token(emu), retry_busy=True)
    assert result["status"] == 202, result
    mark = relay.ms(time.monotonic())
    _after_boot(unit, banners)
    pace = Pace(unit)
    _, s = wait_for(unit, lambda s: s["status"]["kind"] != "unknown", "the first status", 60)
    note = NOTE_BOOT.search(after_last_banner(emu))
    assert note and note.group(2) == "valid", note
    # The note names the entry the switch wrote.
    console = emu_log(unit)[start:]
    assert NOTE_WORDS.findall(console) == [SWITCHING.search(console).group(3)], NOTE_WORDS.findall(console)
    assert s["status"]["kind"] == "paused" and s["status"]["paused_by"] != "user_pause", s["status"]
    assert s["shedding"]["state"] == "fallback" and cap_of(s) == 0, brief(s)

    _run_plant(unit, 6240)
    live_at, _ = wait_for(unit, lambda s: s["shedding"]["state"] == "active", "live readings", MQTT_UP_S)
    fe = relay.wait("FE", mark, 90)
    dwell_ms = (fe - relay.ms(live_at)) * pace.ratio()
    frames = [b for _, b in relay.run_frames(mark)]
    _figures("5.5 update during a stop", {"live_to_fe_ms": round(dwell_ms), "frames": frames})
    # One `$FE`, and no `$FS` after it: the new firmware re-asserts the pause at its start, as after a restart.
    assert frames.count("FE") == 1 and frames[-1] == "FE" and set(frames) <= {"FS", "FE", "SB"}, frames
    assert 28_500 <= dwell_ms <= 40_000, dwell_ms
    wait_for(unit, lambda s: s["status"]["kind"] == "charging", "charging again", 30)
    assert plant.running


# --- 5.7 ------------------------------------------------------------------------------------------------------------

def test_scenario_retained_low_power_never_lifts_the_boot_fallback(unit):
    """5.7 "Retained low load at boot": a restart with only a retained 1000 W: waiting, the cap stays 6000 mA."""
    pub = unit["pub"]
    _live(unit, 0)
    unit["plant"].stop()
    _put_mqtt(unit, use_retained=True)
    pub.send(POWER, 1000, retain=True)
    wait_until(lambda: unit["broker"].retained(POWER, wait_s=1) == "1000", timeout_s=20, what="the retained value")
    _reset_with(unit)
    _wait_replay(unit, "grid_power", 1_000_000)

    def still_waiting(guest_s: float) -> list[dict]:
        seen = samples(unit, guest_s)
        assert all(s["shedding"]["state"] == "fallback" and _input(s)["status"] == "waiting" and cap_of(s) == 6000
                   for s in seen), [brief(s) for s in seen][-3:]
        return seen

    still_waiting(5.5)
    # One live reading more than 5 s after the replay: a retained value counted by N1 would end the fallback here.
    pub.send(POWER, 1000)
    wait_until(lambda: not readings_of(unit)["grid_power"]["retained"], timeout_s=20,
               what="the live reading", step_s=0.3)
    assert still_waiting(2)[-1]["status"]["kind"] == "charging"
    wait_for(unit, lambda s: _input(s)["age_ms"] >= 5100, "5 s after the first live reading", 20, step_s=0.1)
    pub.send(POWER, 1000)
    # The fallback ends; the cap itself then rises through the filter and with a later reading, as after any fallback
    # `min` (D6). None follows here, so only the state is checked.
    _, s = wait_for(unit, lambda s: s["shedding"]["state"] == "active", "live after two live readings", 5)
    assert _input(s)["status"] == "live" and s["shedding"]["reason"] is None, brief(s)


def test_scenario_retained_high_power_lowers_the_cap_at_boot(unit):
    """5.7 "Retained high load at boot": only a retained 20000 W: the cap goes under the fallback value and the charge
    is paused, without the input leaving `waiting`."""
    pub, relay = unit["pub"], unit["relay"]
    pub.clear_retained(POWER)
    _live(unit, 0)
    unit["plant"].stop()
    _put_mqtt(unit, use_retained=True)
    mark = relay.ms(time.monotonic())
    _reset_with(unit, lambda: pub.broker.publish(POWER, "20000", retain=True))
    _wait_replay(unit, "grid_power", 20_000_000)
    _, s = wait_for(unit, lambda s: cap_of(s) == 0 and s["status"]["kind"] == "paused", "the retained load acting", 20)
    assert _input(s)["retained"] is True and _input(s)["status"] == "waiting", brief(s)
    assert (s["shedding"]["state"], s["shedding"]["fallback"]) == ("fallback", "min"), brief(s)
    assert any(b == "FS" for _, b in relay.run_frames(mark)), relay.run_frames(mark)
    seen = samples(unit, 5)
    assert all(cap_of(s) == 0 and s["status"]["kind"] == "paused" for s in seen), [brief(s) for s in seen][-3:]
    pub.clear_retained(POWER)


def _use_retained(unit) -> bool:
    return measurements(unit)["use_retained"]


def test_scenario_retained_dynamic_limit_with_the_option_off(unit):
    """5.7: with "use retained values" off, a retained dynamic limit is still read after a restart and lowers the cap."""
    pub, relay = unit["pub"], unit["relay"]
    _put_mqtt(unit)
    _live(unit, 0)
    mark = relay.ms(time.monotonic())
    _reset_with(unit, lambda: pub.broker.publish(LIMIT, "4000", retain=True))
    _wait_replay(unit, "grid_power_limit", 4_000_000)
    _, s = wait_for(unit, lambda s: s["shedding"]["state"] == "active" and cap_of(s) == 4000 // VOLTS * 1000,
                    "the cap of the retained limit", 120)
    assert s["shedding"]["power_limit_w"] == 4000, s["shedding"]
    assert _use_retained(unit) is False
    relay.wait("SC 17 V", mark, 30)
    pub.clear_retained(LIMIT)
    _put_mqtt(unit)  # a settings change drops the dynamic limit


def test_scenario_broker_restart_replays_retained_values_without_a_pause(unit):
    """5.7 "Retained current after a reconnect while charging", with the power: the broker keeps the last report, restarts
    and replays it: no pause, the same cap."""
    pub, relay, broker, plant = unit["pub"], unit["relay"], unit["broker"], unit["plant"]
    _put_mqtt(unit, use_retained=True)
    _live(unit, 6240, fallback="stop", refresh_delay_s=60)
    plant.retain = True
    watts = 6240 + VOLTS * 12
    wait_until(lambda: broker.retained(POWER, wait_s=1) == str(watts), timeout_s=20, what="the retained report")
    plant.stop()
    mark, sessions = relay.ms(time.monotonic()), _sessions(broker)
    watch = _Watch(unit)
    broker.stop()
    wait_until(lambda: status_of(unit)["state"] != "connected", timeout_s=40, what="Nova sees the broker gone",
               step_s=0.3)
    broker.resume()
    assert broker.retained(POWER) == str(watts), "the broker lost the retained report"
    wait_until(lambda: _sessions(broker) > sessions, timeout_s=MQTT_UP_S, what="Nova's new session", step_s=0.5)
    _wait_replay(unit, "grid_power", watts * 1000)
    samples(unit, 3)
    seen = watch.finish()
    assert all(s["shedding"]["state"] == "active" and cap_of(s) == _cap(6240) and s["status"]["kind"] == "charging"
               for s in seen), [brief(s) for s in seen if cap_of(s) != _cap(6240)][:3]
    assert not relay.run_frames(mark), relay.run_frames(mark)
    plant.running = True
    wait_reading(unit, "grid_power", lambda r: r is not None and not r["retained"])
    plant.stop()
    pub.clear_retained(POWER)
    _put_mqtt(unit)


# --- 5.9 ------------------------------------------------------------------------------------------------------------

def _put_limits(unit, phases: int) -> None:
    status, doc = api(unit, "PUT", LIMITS, {"max_current_ma": EV_A * 1000, "phases": phases}, session=True, timeout=30)
    assert status == 200 and doc["phases"] == phases, (status, doc)


def test_scenario_no_source_then_a_missing_phase(unit):
    """5.9: shedding with MQTT disabled is `no_source`; on a three-phase charger with no L3 topic the current limit is
    `input_missing`. The fallback applies in both."""
    pub, plant = unit["pub"], unit["plant"]
    _put_mqtt(unit)
    _live(unit, 0)
    plant.stop()
    _put_mqtt(unit, enabled=False)
    _, s = wait_for(unit, lambda s: s["shedding"]["reason"] == "no_source", "no source", 10)
    assert s["shedding"]["state"] == "fallback" and cap_of(s) == 6000, brief(s)
    wait_for(unit, lambda s: s["limits"]["permitted_ma"] == 6000, "6 A", 10)
    put_shedding(unit, _shedding(fallback="stop"))
    _, s = wait_for(unit, lambda s: cap_of(s) == 0 and s["status"]["kind"] == "paused", "the pause", 15)
    assert s["limits"]["binding"] == "load_shedding" and s["shedding"]["reason"] == "no_source", brief(s)

    _put_limits(unit, 3)
    put_shedding(unit, _shedding(power_limit_w=None, current_limit_ma=32_000))
    _put_mqtt(unit, grid_current_l3_topic="")

    def report():
        pub.send(L1, "10")
        pub.send(L2, "10")

    report()
    wait_for(unit, lambda s: _input(s, "grid_current_l1").get("value_milli") == 10_000, "L1 read", 10)
    wait_for(unit, lambda s: _input(s, "grid_current_l1")["age_ms"] >= 5100, "5 s later", 20, step_s=0.1)
    report()
    _, s = wait_for(unit, lambda s: _input(s, "grid_current_l1")["status"] == "live", "L1 and L2 live", 10)
    assert set(s["shedding"]["inputs"]) == {"grid_current_l1", "grid_current_l2", "grid_current_l3"}, s["shedding"]
    assert _input(s, "grid_current_l2")["status"] == "live", s["shedding"]
    assert _input(s, "grid_current_l3")["status"] == "missing", s["shedding"]
    assert (s["shedding"]["state"], s["shedding"]["reason"]) == ("fallback", "input_missing"), s["shedding"]
    assert cap_of(s) == 6000, brief(s)

    _put_limits(unit, 1)
    _put_mqtt(unit)


# --- 5.7a, 5.8 ------------------------------------------------------------------------------------------------------

HOUSE_W = 2000
MINUTES = 10
# The dynamic limit of each minute: with 2000 W of house load the true cap is 10, 8, 9 and 7.08 A.
MINUTE_LIMITS_W = [4300, 3840, 4070, 3630, 4300, 3840, 4070, 3630, 4300, 3840]
_STORE = re.compile(r"config: store (\w+) begins")


def _nvs_erases(unit) -> int:
    status, _, doc = http_request(unit["port"], "GET", "/api/v1/info", timeout=20)
    assert status == 200, (status, doc)
    return doc["flash_erases"]["nvs"]


def test_scenario_a_whole_charge_at_the_limit(unit):
    """5.7a and 5.8 in one window of 10 minutes from the plug-in: a constant house load, the true cap 7 to 10 A and
    changed each minute through the dynamic limit, a report on all six topics every second, the meter instant for 5
    minutes then 3 s late. No `$FS` from the plug-in (INV16), no cap below 6000 mA, each minute ends at its true cap, no
    record store but the energy meter's and no `nvs` erase (INV9); the main stack and core 1 high-waters."""
    pub, plant, relay = unit["pub"], unit["plant"], unit["relay"]
    plant.stop()
    pub.clear_retained(POWER, LIMIT)
    _put_limits(unit, 1)
    _put_mqtt(unit)
    put_shedding(unit, _shedding(refresh_delay_s=30, rise_filter_s=10))
    sim_post(unit, "/api/ev/disconnect")
    wait_for(unit, lambda s: s["status"]["kind"] == "disconnected", "unplugged", 30)

    limit = [MINUTE_LIMITS_W[0]]
    _run_plant(unit, HOUSE_W)
    plant.period_s = 1.0
    plant.also = lambda amps: ((L1, round(HOUSE_W / VOLTS + amps, 3)), (L2, "4.0"), (L3, "1.0"), (VOLT, VOLTS),
                               (LIMIT, limit[0]))
    wait_state(unit, "connected", MQTT_UP_S)
    wait_for(unit, lambda s: s["shedding"]["state"] == "active" and cap_of(s) == 10_000, "live before the plug-in", 60)
    erases, log_start = _nvs_erases(unit), len(emu_log(unit))
    mark = relay.ms(time.monotonic())
    sim_post(unit, "/api/ev/connect")
    sim_post(unit, "/api/ev/request_charge")

    # Both watches start at the plug-in: a pause at the start of the charge is the case INV16 names.
    start = time.monotonic()
    low, ends, states, charged = [], [], 0, False
    for minute in range(MINUTES):
        limit[0] = MINUTE_LIMITS_W[minute]
        plant.delay_s = 0.0 if minute < MINUTES // 2 else 3.0
        last = None
        while time.monotonic() < start + 60 * (minute + 1):
            assert plant.error is None, plant.error
            if s := try_state(unit):
                states, last = states + 1, s
                kind = s["status"]["kind"]
                charged = charged or kind == "charging"
                if cap_of(s) is None or cap_of(s) < 6000 or kind == "paused" or (charged and kind != "charging"):
                    low.append((minute, round(time.monotonic() - start, 1), brief(s)))
            time.sleep(1)
        want = (limit[0] - HOUSE_W) // VOLTS * 1000
        sc = [b for _, b in relay.commands(mark) if b.startswith("SC ")]
        ends.append({"minute": minute, "cap": cap_of(last), "want": want, "sc": sc[-1] if sc else None,
                     "amps": sim_get(unit, "/api/evse/status")["actual_current"]})

    plant.stop()
    fs = [ms for ms, b in relay.run_frames(mark) if b == "FS"]
    stores = _STORE.findall(emu_log(unit)[log_start:])
    erased = _nvs_erases(unit) - erases
    main = main_stack_high_water(unit["emu_log"], after_ms=stats(unit)["uptime_ms"])
    core1 = stats(unit)["stack"]["control_used"]
    sent = sum(b.startswith("SC ") for _, b in relay.commands(mark))
    _figures("5.7a and 5.8", {"states": states, "sc_commands": sent, "fs_after_plug_in": len(fs), "below": len(low),
                              "nvs_erases": erased, "stores": sorted(set(stores)), "store_count": len(stores),
                              "main_stack_bytes": main, "core1_stack_bytes": core1, "minutes": ends})
    assert not fs, f"`$FS` after the plug-in: {fs}"
    assert not low, low[:3]
    wrong = [e for e in ends if e["cap"] != e["want"] or e["sc"] != f"SC {e['want'] // 1000} V"
             or e["amps"] != e["want"] // 1000]
    assert not wrong, wrong
    assert erased == 0 and set(stores) == {"Energy"}, (erased, stores)  # `Energy`: the watch of stores is not blind
    assert main <= STACK_BOUND, main


# --- m5-overrun-signal, group 6 -------------------------------------------------------------------------------------

DELAY_S = 10  # the shortest overrun delay
DWELL_S = 30  # Nova's resume dwell, which starts when the cap allows a charge again
CAR_OFF = {"soc_topic": "", "range_topic": "", "range_unit": "km", "charge_time_left_topic": "",
           "charge_limit_topic": ""}


def _use_signal(unit, delay_s: int = DELAY_S, **over) -> None:
    """The signal on its topic, beside the meter's. `test_http_inputs.py` puts it over HTTP instead."""
    _put_mqtt(unit, grid_overrun_topic=SIGNAL, grid_overrun_delay_s=delay_s, **over)


def _at(relay: Relay, body: str, since_ms: float, pace: Pace, expected_s: int) -> int:
    """The relay time of the first `$<body>` after `since_ms`: within 2 s of `expected_s` of the unit's clock."""
    at = relay.wait(body, since_ms, expected_s + 20)
    got_s = (at - since_ms) * pace.ratio() / 1000
    _figures("overrun", {"frame": body, "after_s": round(got_s, 1), "expected_s": expected_s})
    assert abs(got_s - expected_s) <= 2, f"`${body}` after {got_s:.1f} s, expected {expected_s} s"
    return at


def _currents(relay: Relay, since_ms: float, until_ms: float = float("inf")) -> list[tuple[int, int]]:
    """`(relay ms, A)` of each `$SC`."""
    return [(ms, int(b.split()[1])) for ms, b in relay.commands(since_ms, until_ms) if b.startswith("SC ")]


def _reason(state: dict):
    return state["shedding"]["reason"]


def _paused_by_signal(state: dict) -> bool:
    return cap_of(state) == 0 and state["status"]["kind"] == "paused" and _reason(state) == "overrun_signal"


def test_scenario_signal_is_absent_from_a_unit_stored_without_it(unit):
    """6.5: the unit's record has no signal: no source and a delay of 15 s, no reading."""
    doc = measurements(unit)
    assert (doc["grid_overrun_topic"], doc["grid_overrun_delay_s"]) == ("", 15), doc
    assert doc["readings"]["grid_overrun"] is None, doc


def test_scenario_signal_without_a_live_reading(unit):
    """6.1 and 6.3: the fallback `min` and a lost meter: the signal pauses after twice the delay. Off, the pause lasts
    for the rise filter time with the meter still lost, then one `$FE` with 6 A in force, after the resume dwell."""
    relay, plant, pub = unit["relay"], unit["plant"], unit["pub"]
    _use_signal(unit)
    _live(unit, 4400, refresh_delay_s=5, rise_filter_s=35)
    plant.stop()
    wait_for(unit, lambda s: _reason(s) == "input_stale" and cap_of(s) == 6000
             and s["limits"]["permitted_ma"] == 6000, "6 A of the fallback", 30)
    pace, mark = Pace(unit), relay.ms(time.monotonic())
    pub.send(SIGNAL, "ON")
    _at(relay, "FS", mark, pace, 2 * DELAY_S)
    wait_for(unit, _paused_by_signal, "the pause by the signal", 10)
    time.sleep(3)
    pace, off_ms = Pace(unit), relay.ms(time.monotonic())
    pub.send(SIGNAL, "OFF")
    seen = samples(unit, 30)
    assert all(_paused_by_signal(s) for s in seen), [brief(s) for s in seen if not _paused_by_signal(s)][:3]
    fe = _at(relay, "FE", off_ms, pace, 35 + DWELL_S)
    assert _currents(relay, 0, fe)[-1][1] == 6, _currents(relay, mark, fe)
    assert [b for _, b in relay.run_frames(mark)] == ["FS", "FE"], relay.run_frames(mark)
    wait_for(unit, lambda s: cap_of(s) == 6000 and s["status"]["kind"] == "charging"
             and _reason(s) == "input_stale", "the fallback again", 20)


def test_scenario_signal_with_a_meter_that_stops(unit):
    """6.1: the meter stops as the signal comes on: 6 A after the delay, the pause when the last reading is stale. The
    meter back does not end it. Off: the rise filter time, `$FE` at 6 A after the resume dwell, and the rise 40 s after
    the pause ended."""
    relay, plant, pub = unit["relay"], unit["plant"], unit["pub"]
    _use_signal(unit)
    _live(unit, 4400, refresh_delay_s=25, rise_filter_s=35)
    plant.stop()
    pace, mark = Pace(unit), relay.ms(time.monotonic())
    plant.tick()  # the last report
    pub.send(SIGNAL, "ON")
    _at(relay, "SC 6 V", mark, pace, DELAY_S)
    _at(relay, "FS", mark, pace, 25)
    plant.running = True
    wait_for(unit, lambda s: _input(s)["status"] == "live" and _paused_by_signal(s), "the meter back", 30)
    seen = samples(unit, 4)
    assert all(_paused_by_signal(s) for s in seen), [brief(s) for s in seen][-3:]
    pace, off_ms = Pace(unit), relay.ms(time.monotonic())
    pub.send(SIGNAL, "OFF")
    fe = _at(relay, "FE", off_ms, pace, 35 + DWELL_S)
    assert _currents(relay, 0, fe)[-1][1] == 6, _currents(relay, mark, fe)
    deadline = time.monotonic() + 70
    while not (higher := [(ms, a) for ms, a in _currents(relay, off_ms) if a > 6]):
        assert time.monotonic() < deadline, "no rise above 6 A"
        time.sleep(0.2)
    rise_s = (higher[0][0] - off_ms) * pace.ratio() / 1000
    _figures("overrun", {"rise_after_off_s": round(rise_s, 1), "expected_s": 35 + 40})
    # Never early. The cap rises on the receipt of a reading, so up to one report later. 14 A first: a rise counts the
    # lowest current of the car over the filter time, none while it was paused.
    assert -0.5 <= rise_s - (35 + 40) <= plant.period_s + 2, rise_s
    assert higher[0][1] == (LIMIT_W - 4400 - VOLTS * 6) // VOLTS, higher[0]
    assert [b for _, b in relay.run_frames(mark)] == ["FS", "FE"], relay.run_frames(mark)


def test_scenario_signal_and_a_reading_before_the_delay(unit):
    """6.2: a reading over the limit 5 s after the signal gives its exact cut at once and starts the delay again: a signal
    that ends within it never brings 6 A."""
    relay, plant, pub = unit["relay"], unit["plant"], unit["pub"]
    _use_signal(unit)
    _live(unit, 0, refresh_delay_s=60)
    plant.stop()
    mark, on_ms = relay.ms(time.monotonic()), stats(unit)["uptime_ms"]
    pub.send(SIGNAL, "ON")
    wait_uptime(unit, on_ms + 5000)
    plant.house_w = 4400
    sent = relay.ms(time.monotonic())
    assert plant.tick() == 4400 + VOLTS * EV_A
    cut = relay.wait("SC 20 V", sent, 10)
    assert cut - sent <= 2000, f"the cut after {cut - sent:.0f} ms"
    wait_for(unit, lambda s: cap_of(s) == 20_000 and _reason(s) == "overrun_signal", "the cut under the signal", 10)
    plant.running = True
    wait_uptime(unit, on_ms + 12_000)  # past the first delay, within the one that the reading started
    pub.send(SIGNAL, "OFF")
    wait_for(unit, lambda s: _reason(s) is None, "the signal off", 5)
    wait_uptime(unit, on_ms + 19_000)
    s = try_state(unit)
    assert s and cap_of(s) == 20_000 and s["status"]["kind"] == "charging", s and brief(s)
    assert min(a for _, a in _currents(relay, mark)) == 20, _currents(relay, mark)
    assert not relay.run_frames(mark), relay.run_frames(mark)


def test_scenario_signal_stays_on_with_readings_within_the_limit(unit):
    """6.2 and S7: 6 A for 2 minutes and no pause while the readings are within the limit; the first one over it then
    pauses. The signal writes no flash."""
    relay, plant, pub = unit["relay"], unit["plant"], unit["pub"]
    _use_signal(unit)
    _live(unit, 4400, refresh_delay_s=30)
    erases, log_start = _nvs_erases(unit), len(emu_log(unit))
    pace, mark = Pace(unit), relay.ms(time.monotonic())
    pub.send(SIGNAL, "ON")
    lowered = _at(relay, "SC 6 V", mark, pace, DELAY_S)

    def held(s):
        return (s["shedding"]["state"] == "active" and cap_of(s) == 6000 and _reason(s) == "overrun_signal"
                and s["status"]["kind"] == "charging")

    wait_for(unit, held, "6 A in the state", 5)  # published a moment after the frame
    seen = samples(unit, 120, step_s=2)
    assert all(held(s) for s in seen), [brief(s) for s in seen if not held(s)][:3]
    assert {a for _, a in _currents(relay, lowered)} <= {6}, _currents(relay, lowered)
    assert not relay.run_frames(mark), relay.run_frames(mark)
    plant.stop()
    plant.house_w = 9000
    over = relay.ms(time.monotonic())
    assert plant.tick() == 9000 + VOLTS * 6
    paused = relay.wait("FS", over, 10)
    assert paused - over <= 2000, f"`$FS` after {paused - over:.0f} ms"
    wait_for(unit, _paused_by_signal, "the pause by the reading", 10)
    pub.send(SIGNAL, "OFF")
    stores = set(_STORE.findall(emu_log(unit)[log_start:]))
    assert stores <= {"Energy"} and _nvs_erases(unit) == erases, (stores, _nvs_erases(unit) - erases)


def test_scenario_signal_unavailable_then_a_restart_of_nova(unit):
    """6.3 and 6.5: `unavailable` ends the signal before it acts. Nova restarted while it is on: the settings are read
    back, the signal is off until its next message and the cap is the readings' again."""
    relay, plant, pub = unit["relay"], unit["plant"], unit["pub"]
    delay_s = 20  # a stored value that is neither the default nor the other scenarios'
    _use_signal(unit, delay_s)
    _live(unit, 4400, refresh_delay_s=30)
    mark, on_ms = relay.ms(time.monotonic()), stats(unit)["uptime_ms"]
    pub.send(SIGNAL, "ON")
    wait_for(unit, lambda s: _reason(s) == "overrun_signal", "the signal", 5)
    pub.send(SIGNAL, "unavailable")
    wait_for(unit, lambda s: _reason(s) is None, "the signal off", 5)
    assert readings_of(unit)["grid_overrun"]["error"] == "not_a_number"
    wait_uptime(unit, on_ms + (delay_s + 3) * 1000)
    assert {a for _, a in _currents(relay, mark)} <= {20}, _currents(relay, mark)

    pace, mark = Pace(unit), relay.ms(time.monotonic())
    pub.send(SIGNAL, "ON")
    _at(relay, "SC 6 V", mark, pace, delay_s)
    stored = measurements(unit)
    assert (stored["grid_overrun_topic"], stored["grid_overrun_delay_s"]) == (SIGNAL, delay_s), stored
    _reset_with(unit)
    wait_state(unit, "connected", MQTT_UP_S)
    got = measurements(unit)
    assert {k: v for k, v in got.items() if k not in ("readings", "mqtt_state")} \
        == {k: v for k, v in stored.items() if k not in ("readings", "mqtt_state")}
    assert got["readings"]["grid_overrun"] is None, got["readings"]

    def free(s):
        return cap_of(s) == 20_000 and s["limits"]["permitted_ma"] == 20_000 and _reason(s) is None

    wait_for(unit, free, "20 A after the restart", 90)
    seen = samples(unit, delay_s + 3)
    assert all(free(s) for s in seen), [brief(s) for s in seen if not free(s)][:3]
    pub.send(SIGNAL, "ON")  # subscribed again
    wait_reading(unit, "grid_overrun", lambda r: r is not None and r["value_milli"] == 1000)
    pub.send(SIGNAL, "OFF")
    wait_for(unit, lambda s: _reason(s) is None, "the signal off", 5)


def _broker_restart(unit) -> None:
    """The broker goes and comes back (persistence on): Nova's new session, with what the broker kept replayed."""
    broker = unit["broker"]
    sessions, dropped = _sessions(broker), status_of(unit)["dropped"]["retained"]
    broker.stop()
    wait_until(lambda: status_of(unit)["state"] != "connected", timeout_s=40, what="Nova sees the broker gone",
               step_s=0.3)
    broker.resume()
    wait_until(lambda: _sessions(broker) > sessions, timeout_s=MQTT_UP_S, what="Nova's new session", step_s=0.5)
    wait_until(lambda: status_of(unit)["dropped"]["retained"] > dropped, timeout_s=20, what="the replay dropped",
               step_s=0.3)


def test_scenario_signal_retained_is_ignored_at_a_broker_restart(unit):
    """6.3, "use retained values" on: the broker's loss keeps the signal on; its retained `ON`, replayed to the new
    session, is never taken: not while the signal is on (no newer receive time), not after it went off."""
    pub, plant, broker = unit["pub"], unit["plant"], unit["broker"]
    _use_signal(unit, use_retained=True)
    _live(unit, 4400, refresh_delay_s=300)
    try:
        since = time.monotonic()
        pub.send(SIGNAL, "ON", retain=True)  # live to Nova, and kept by the broker
        wait_for(unit, lambda s: cap_of(s) == 6000 and _reason(s) == "overrun_signal", "6 A", 25)
        _broker_restart(unit)
        assert broker.retained(SIGNAL) == "ON", "the broker lost the retained signal"
        reading = readings_of(unit)["grid_overrun"]
        age_ms, held_ms = reading["age_ms"], (time.monotonic() - since) * 1000
        assert reading["value_milli"] == 1000 and not reading["retained"], reading
        assert age_ms >= 0.75 * held_ms, f"the receive time moved: {age_ms} ms after {held_ms:.0f} ms"
        wait_for(unit, lambda s: _reason(s) == "overrun_signal", "the signal still on", 5)

        pub.send(SIGNAL, "OFF")
        wait_for(unit, lambda s: _reason(s) is None, "the signal off", 5)
        _broker_restart(unit)
        assert broker.retained(SIGNAL) == "ON"
        seen = samples(unit, DELAY_S + 3)
        assert all(_reason(s) is None for s in seen), [brief(s) for s in seen][-3:]
        assert readings_of(unit)["grid_overrun"]["value_milli"] == 0
    finally:
        pub.clear_retained(SIGNAL)


def test_scenario_signal_subscription_refused(unit):
    """6.3, S8: a broker that refuses the signal topic alone: one session that goes on, the readings live and the car's
    topic asked after it, the error `refused`, and no signal."""
    plant, soc = unit["plant"], "nova/car/soc"
    plant.stop()
    put_resource(unit, "/api/v1/installer/vehicle", {**CAR_OFF, "soc_topic": soc})
    try:
        with StubBroker(refuse=(SIGNAL,)) as stub:
            put(unit, settings(stub, grid_power_limit_topic=LIMIT, grid_overrun_topic=SIGNAL,
                               grid_overrun_delay_s=DELAY_S, use_retained=False))
            put_shedding(unit, _shedding(refresh_delay_s=30))
            wait_until(lambda: (st := status_of(unit))["state"] == "connected" and st["last_error"] == "refused"
                       and soc in stub.subscriptions, timeout_s=MQTT_UP_S, what="the refusal", step_s=0.3)
            end = time.monotonic() + 12
            while time.monotonic() < end:
                amps = sim_get(unit, "/api/evse/status")["actual_current"]
                stub.publish((POWER, str(4400 + VOLTS * amps)))
                time.sleep(2)
            s = try_state(unit)
            assert s and s["shedding"]["state"] == "active" and _input(s)["status"] == "live" and _reason(s) is None, \
                s and brief(s)
            assert readings_of(unit)["grid_overrun"] is None
            status = status_of(unit)
            assert status["state"] == "connected" and stub.connections == 1, (status, stub.connections)
            assert stub.subscriptions == [*TOPICS.values(), LIMIT, SIGNAL, soc], stub.subscriptions
    finally:
        put_resource(unit, "/api/v1/installer/vehicle", CAR_OFF)
        _put_mqtt(unit, grid_overrun_topic="", grid_overrun_delay_s=15)
