"""L2: solar charging on the full chain (change m2-solar-divert, task 7.3; spec `solar-divert`, design D1 to D7):
`test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator), a
Mosquitto broker on the host and the publisher and house plant of `shedding_support`.

One unit serves every scenario, in file order (each starts from the state the one before left): single-phase, 16 A, the
vehicle in the simulator's direct mode (it draws what the pilot allows), hold 30 s, refresh delay 10 s, a reading every
2 s. The plant publishes grid power = house + 230 V x the vehicle's current, so with a negative `house` (the sun left
over) the grid surplus allows -house / 230 amperes, whatever the vehicle draws.

Oracles: `GET /api/v1/state` and the relay's frame log (`$SC`, `$FS`, `$FE`, `$SB` with their times), both for every
case; `/debug/stats` `flash.ops` and the `nvs` bytes for the last one. A start takes 60 s of sun from the first good
value and the 30 s resume dwell; durations on the host are turned into device time with `Pace`.

L2 evidence only: esp-emu's clock and network, a simulated controller and vehicle, Mosquitto in Docker. Real meters,
batteries, vehicles and controller timing are L3. Switched on as test_mqtt.py (NOVA_L2_MQTT=1). About 22 minutes, 6
of them in the last scenario. Logs and `figures.txt` in `artifacts/solar/`.
"""
import json
import os
import shutil
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, exchanges, pytest_missing, relay_text, stats, try_state
from mqtt_support import Broker, nvs_args
from nvs_support import nvs_row
from shedding_support import POWER, VOLTS, Pace, Plant, Pub, Relay, sim_post, wait_uptime
from test_http import wait_until
from test_ota import BANNER
from test_reset import REBOOT_WAIT_S, RESTART, chain_unit
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

SOLAR = "/api/v1/installer/solar"
MODE, PAUSE, RESUME = "/api/v1/commands/mode", "/api/v1/commands/pause", "/api/v1/commands/resume"
BATTERY_POWER, SOLAR_POWER = "nova/meter/battery_power", "nova/meter/solar_power"
# The plant's own grid topic when a scenario publishes the grid power itself.
UNUSED = "nova/meter/unused"
MAX_A = 16
HOLD_S = 30
# A sun of 2400 W: 10 A on the grid surplus, 9 A with the 200 W that battery first leaves to the grid.
SUN_W = 2400
CLOUD_W = -500
# The meter shows the vehicle's current of this long ago, so after `$GG` does. A meter that is first makes the current
# that the vehicle takes at once look like a surplus that is gone, and the cap stays at 6 A for 60 s (design D4, "Left
# over"): the simulator's vehicle does take it at once.
METER_DELAY_S = 3.0
ASKS = ("FS", "FE", "SB")


def _artifacts() -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "solar"


def _figures(name: str, figures: dict) -> None:
    line = f"7.3 {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


@pytest.fixture(scope="module")
def unit():
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    shutil.rmtree(_artifacts(), ignore_errors=True)
    _artifacts().mkdir(parents=True)
    with Broker() as broker:
        args, secrets = nvs_args(broker)
        topics = ("--mqtt-topic", f"battery_power={BATTERY_POWER}", "--mqtt-topic", f"solar_power={SOLAR_POWER}")
        with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts() / "chain", emu_timeout="7200s",
                        limit_ma=MAX_A * 1000, nvs_args=(*args, *topics), secrets=secrets or None) as unit:
            sim_post(unit, "/api/ev/mode", {"direct_mode": True})
            sim_post(unit, "/api/ev/direct_current", {"amps": 32})
            pub = Pub(broker)
            plant = Plant(unit, pub)
            unit.update(pub=pub, plant=plant, relay=Relay(unit))
            try:
                yield unit
            finally:
                plant.close()
                pub.close()


# --- the two oracles -----------------------------------------------------------------------------------------------

def _cap(s: dict):
    return s["limits"]["caps"]["solar"]


def _brief(s: dict) -> dict:
    return {"mode": s["mode"], "status": s["status"], "cap": _cap(s), "permitted": s["limits"]["permitted_ma"],
            "gates": s["closed_gates"], "solar": s["solar"], "resume_in_ms": s.get("resume_in_ms")}


def _wait(unit, pred, what: str, timeout_s: float = 30) -> dict:
    """The first state document that satisfies `pred`."""
    deadline = time.monotonic() + timeout_s
    last = None
    while True:
        assert unit["plant"].error is None, f"the plant stopped: {unit['plant'].error!r}"
        if s := try_state(unit):
            last = s
            if pred(s):
                return s
        assert time.monotonic() < deadline, f"{what} not seen in {timeout_s} s; last: {last and _brief(last)}"
        time.sleep(0.2)


def _now(unit) -> float:
    return unit["relay"].ms(time.monotonic())


def _frames(unit, after_ms: float) -> list[str]:
    """Nova's commands since `after_ms` that are not polls."""
    return [b for _, b in unit["relay"].commands(after_ms) if not b.startswith(("G", "SY"))]


def _asks(unit, after_ms: float) -> list[str]:
    """`$FS`, `$FE` and `$SB` since `after_ms`."""
    return [b for _, b in unit["relay"].run_frames(after_ms)]


def _paused_for_sun(s: dict) -> bool:
    return (s["mode"] == "solar" and _cap(s) == 0 and s["status"] == {**s["status"], "kind": "paused",
            "paused_by": "gate"} and s["closed_gates"] == ["below_minimum"] and s["limits"]["binding"] == "solar")


def _charging(amps: int, state: str = "following"):
    return lambda s: (s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] == amps * 1000
                      and _cap(s) == amps * 1000 and s["solar"]["state"] == state)


# --- the plant -----------------------------------------------------------------------------------------------------

def _meter(unit, house_w: int, also=None, topic: str = POWER) -> tuple[float, Pace]:
    """The house as given from a report sent now on; returns the relay time just before it, and the pace from there."""
    plant = unit["plant"]
    plant.stop()
    plant.house_w, plant.also, plant.topic, plant.delay_s = house_w, also, topic, METER_DELAY_S
    # After a silence, the current of before it is not what the meter saw last.
    if plant._history and time.monotonic() - plant._history[-1][0] > 2 * plant.period_s + 1:
        plant._history.clear()
    since, pace = _now(unit), Pace(unit)
    plant.tick()
    plant.running = True
    return since, pace


def _sun(unit, sun_w: int = SUN_W) -> tuple[float, Pace]:
    return _meter(unit, -sun_w)


def _guest_s(since_ms: float, at_ms: float, pace: Pace) -> float:
    return (at_ms - since_ms) / 1000 * pace.ratio()


def _start(unit, since_ms: float, pace: Pace, amps: int, name: str, low_s: float = 89.0, high_s: float = 101.0) -> int:
    """The one start that a sun given at `since_ms` brings: not before 60 s of it and the 30 s dwell, the solar
    current accepted by the controller before `$FE`; then the charge in the state. Returns the `$FE`'s relay time."""
    relay = unit["relay"]
    fe = relay.wait("FE", since_ms, 130)
    delay_s = _guest_s(since_ms, fe, pace)
    _figures(name, {"fe_after_first_sun_s": round(delay_s, 1), "amps": amps})
    assert low_s <= delay_s <= high_s, f"`$FE` {delay_s:.1f} s after the first good value"
    sc = [e for e in exchanges(relay_text(unit)) if since_ms <= e["ms"] <= fe and e["body"].startswith("SC ")]
    assert sc and sc[-1]["body"] == f"SC {amps} V" and (sc[-1]["reply"] or "").startswith("$OK"), sc
    assert all(int(e["body"].split()[1]) <= amps for e in sc), sc
    _wait(unit, _charging(amps), f"a solar charge at {amps} A", 30)
    assert _asks(unit, since_ms) == ["FE"], _frames(unit, since_ms)
    return fe


def _pause_after_hold(unit, since_ms: float, pace: Pace, name: str, late_s: float = 4) -> None:
    """`$FS` one hold time after `since_ms`, not before, and Nova's own pause for the sun in the state."""
    fs = unit["relay"].wait("FS", since_ms, 60)
    delay_s = _guest_s(since_ms, fs, pace)
    _figures(name, {"fs_after_s": round(delay_s, 1)})
    # The conversion from host time errs by about a second (29.2 s read for 30.000 s on the unit's console, 2027-01-01).
    assert HOLD_S - 1.5 <= delay_s <= HOLD_S + late_s, f"`$FS` {delay_s:.1f} s after the first reading without sun"
    _wait(unit, _paused_for_sun, "Nova's pause for the sun", 10)
    assert _asks(unit, since_ms) == ["FS"], _frames(unit, since_ms)


def _no_start(unit, since_ms: float, seconds: float) -> None:
    """For `seconds` of device time: paused for the sun, and no `$FE` nor `$SB` since `since_ms`."""
    end_ms = stats(unit)["uptime_ms"] + seconds * 1000
    while stats(unit)["uptime_ms"] < end_ms:
        s = try_state(unit)
        assert s is None or _paused_for_sun(s), _brief(s)
        time.sleep(0.5)
    assert not {"FE", "SB"} & set(_asks(unit, since_ms)), _frames(unit, since_ms)


# --- the settings and commands -------------------------------------------------------------------------------------

def _settings(**over) -> dict:
    return {"enabled": True, "reference": "grid", "accepted_grid_power_w": 0, "hold_s": HOLD_S, "battery": "none",
            "refresh_delay_s": 10, **over}


def _put(unit, **over) -> None:
    """`PUT installer/solar`, retried while the image is not yet marked valid (about 31 s after a start)."""
    doc, deadline = _settings(**over), time.monotonic() + 120
    while True:
        status, answer = api(unit, "PUT", SOLAR, doc, session=True, timeout=30)
        if status == 409 and answer["error"]["code"] == "image_not_confirmed" and time.monotonic() < deadline:
            time.sleep(2)
            continue
        assert (status, answer) == (200, doc), (status, answer)
        return


def _post(unit, path: str, body: dict | None = None) -> None:
    status, answer = api(unit, "POST", path, body or {})
    assert status == 200, (path, status, answer)


def _mode(unit, mode: str) -> None:
    _post(unit, MODE, {"mode": mode})


def _restart(unit) -> None:
    """The installer's restart, returning once the unit answers again."""
    banners = emu_log(unit).count(BANNER)
    status, answer = api(unit, "POST", RESTART, {}, session=True)
    assert status == 202, (status, answer)
    wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=REBOOT_WAIT_S + 150, what="the chip to restart",
               step_s=0.5)
    wait_until(lambda: try_state(unit), timeout_s=REBOOT_WAIT_S, what="the unit to answer again", step_s=0.5)


# --- option refusals -----------------------------------------------------------------------------------------------

def test_scenario_mode_solar_with_the_option_off(unit):
    """"Mode Solar with the option off": 409 `solar_off`, the mode and the charge untouched; then the option is stored."""
    _wait(unit, lambda s: s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] == MAX_A * 1000,
          "the charge in mode Normal", 90)
    # The boot's own `$SB`, about 30 s after it: before any scenario counts the frames.
    unit["relay"].wait("SB", 0, 60)
    # The house takes 1000 W: no sun at all.
    _meter(unit, 1000)
    mark = _now(unit)
    _put(unit, enabled=False)
    status, answer = api(unit, "POST", MODE, {"mode": "solar"})
    assert (status, answer["error"]["code"]) == (409, "solar_off"), (status, answer)
    s = try_state(unit)
    assert s["mode"] == "normal" and not s["solar"]["enabled"] and s["solar"]["state"] == "off", _brief(s)

    _put(unit)
    s = _wait(unit, lambda s: s["solar"]["enabled"] and s["solar"]["grid_power_w"] is not None, "the option on", 20)
    assert s["mode"] == "normal" and s["solar"]["state"] == "off" and _cap(s) is None, _brief(s)
    assert s["limits"]["permitted_ma"] == MAX_A * 1000 and not _asks(unit, mark), (_brief(s), _frames(unit, mark))


# --- mode Solar during a charge without sun ------------------------------------------------------------------------

def test_scenario_mode_solar_during_a_charge_without_sun(unit):
    """"No sun": 6 A within a control turn, `$FS` after the hold; turning the option off in mode Solar is refused with
    409 `solar_mode_active` and changes nothing."""
    relay = unit["relay"]
    since, pace = _now(unit), Pace(unit)
    _mode(unit, "solar")
    relay.wait("SC 6 V", since, 10)
    s = _wait(unit, lambda s: s["solar"]["state"] == "holding", "the hold", 10)
    assert s["mode"] == "solar" and _cap(s) == 6000 and s["limits"]["binding"] == "solar", _brief(s)
    assert s["status"]["kind"] == "charging" and 0 < s["solar"]["hold_left_ms"] <= HOLD_S * 1000, _brief(s)

    status, answer = api(unit, "PUT", SOLAR, _settings(enabled=False), session=True, timeout=30)
    assert (status, answer["error"]["code"]) == (409, "solar_mode_active"), (status, answer)
    s = try_state(unit)
    assert s["solar"]["enabled"] and s["solar"]["state"] == "holding" and _cap(s) == 6000, _brief(s)

    _pause_after_hold(unit, since, pace, "mode Solar during a charge")


# --- Resume and Off to Solar without sun ----------------------------------------------------------------------------

def test_scenario_resume_and_off_to_solar_without_sun(unit):
    """"A resume in mode Solar waits for the sun": Off then Solar, and a user pause then Resume, are accepted without
    sun; each leaves Nova's own pause for the sun, with no `$FE` nor `$SB`. The 30 s rule still refuses a resume."""
    mark = _now(unit)
    _mode(unit, "off")
    s = _wait(unit, lambda s: s["mode"] == "off" and s["status"]["paused_by"] == "mode_off", "mode Off", 10)
    assert s["solar"]["state"] == "off" and _cap(s) is None, _brief(s)
    _mode(unit, "solar")
    s = _wait(unit, _paused_for_sun, "Off to Solar without sun", 10)
    assert s["solar"]["state"] == "waiting", _brief(s)
    _no_start(unit, mark, 5)

    _post(unit, PAUSE)
    _wait(unit, lambda s: s["status"]["paused_by"] == "user_pause", "the user pause", 10)
    deadline = time.monotonic() + 60
    while (answer := api(unit, "POST", RESUME, {}))[0] == 409 and time.monotonic() < deadline:
        assert answer[1]["error"]["code"] == "too_soon" and answer[1]["error"]["retry_after_s"] <= 30, answer
        time.sleep(2)
    assert answer[0] == 200, answer
    s = _wait(unit, _paused_for_sun, "the resume turned into a pause for the sun", 10)
    assert s["solar"]["state"] == "waiting", _brief(s)
    _no_start(unit, mark, 5)
    assert set(_asks(unit, mark)) <= {"FS"}, _frames(unit, mark)


# --- start, rise, cloud, hold, pause, return ------------------------------------------------------------------------

def test_scenario_sun_starts_then_raises_the_charge(unit):
    """"Steady sun" and the rise: one `$FE` after 60 s of 10 A and the dwell, `$SC 10 V` first; then 13 A of sun raise
    the current after 60 s, and not before."""
    since, pace = _sun(unit)
    s = _wait(unit, lambda s: s["solar"]["grid_power_w"] == -SUN_W, "the sun seen", 10)
    assert _paused_for_sun(s) and s["solar"]["state"] == "waiting", _brief(s)
    _start(unit, since, pace, 10, "start")

    since, pace = _sun(unit, 3100)
    wait_uptime(unit, stats(unit)["uptime_ms"] + 55_000)
    s = try_state(unit)
    assert _charging(10)(s), _brief(s)
    assert not [b for b in _frames(unit, since) if b.startswith("SC ") and b != "SC 10 V"], _frames(unit, since)
    at = unit["relay"].wait("SC 13 V", since, 30)
    rise_s = _guest_s(since, at, pace)
    _figures("rise", {"sc_after_more_sun_s": round(rise_s, 1)})
    # Not only 60 s of more sun: the readings taken while the vehicle began to draw, whose lowest current is 0, have to
    # leave the 60 s too (the 10 s the current keeps its low, and the window's 5 s of rounding).
    assert 59.5 <= rise_s <= 80, f"`$SC 13 V` {rise_s:.1f} s after more sun"
    _wait(unit, _charging(13), "13 A of sun", 15)
    assert not _asks(unit, since), _frames(unit, since)


def test_scenario_cloud_hold_pause_and_the_sun_returns(unit):
    """"Cloud longer than the hold", then the return of the sun: 6 A at the next reading, `$FS` 30 s later and not
    before, and one start when the sun has been steady again."""
    since, pace = _meter(unit, -CLOUD_W)
    at = unit["relay"].wait("SC 6 V", since, 10)
    assert _guest_s(since, at, pace) <= 4, at - since
    s = _wait(unit, _charging(6, "holding"), "the hold at 6 A", 10)
    first_left = s["solar"]["hold_left_ms"]
    _wait(unit, lambda s: (s["solar"]["hold_left_ms"] or HOLD_S * 1000) < first_left - 5000, "the hold to run", 15)
    _pause_after_hold(unit, since, pace, "cloud")

    since, pace = _sun(unit)
    _start(unit, since, pace, 10, "return of the sun")


# --- a bad value, then a dead feed ----------------------------------------------------------------------------------

def test_scenario_bad_value_then_a_dead_feed(unit):
    """"Cloud, then a dead meter" with `unavailable`: 6 A at once with the reason, two good values give the readings
    back without ending the hold, then the feed stops: one timer, `$FS` 30 s after the bad value; nothing starts."""
    plant = unit["plant"]
    plant.stop()
    since, pace = _now(unit), Pace(unit)
    unit["pub"].send(POWER, "unavailable")
    unit["relay"].wait("SC 6 V", since, 10)
    s = _wait(unit, lambda s: s["solar"]["reason"] == "input_error", "the bad value seen", 10)
    assert s["solar"]["state"] == "no_data" and _cap(s) == 6000 and s["status"]["kind"] == "charging", _brief(s)

    plant.running = True
    s = _wait(unit, _charging(6, "holding"), "live readings again, the hold going on", 15)
    assert s["solar"]["reason"] is None and s["solar"]["hold_left_ms"] < (HOLD_S - 3) * 1000, _brief(s)
    plant.stop()
    s = _wait(unit, lambda s: s["solar"]["reason"] == "input_stale", "the dead feed", 25)
    assert s["solar"]["state"] == "no_data" and _cap(s) == 6000 and s["solar"]["grid_power_w"] is None, _brief(s)

    _pause_after_hold(unit, since, pace, "bad value then dead feed")
    _no_start(unit, since, 5)


# --- restarts -------------------------------------------------------------------------------------------------------

def test_scenario_restart_during_a_solar_pause(unit):
    """"Restart in the night": after the installer restart the pause is still Nova's (never a user pause), and
    the sun starts the charge."""
    mark = _now(unit)
    _restart(unit)
    s = _wait(unit, lambda s: s["link"] == "up" and s["status"]["kind"] == "paused", "the link after the restart", 60)
    assert _paused_for_sun(s) and s["solar"]["state"] in ("waiting", "no_data"), _brief(s)
    _no_start(unit, mark, 10)

    since, pace = _sun(unit)
    # The readings are new: two of them make the input live, and the 60 s count from the first.
    _start(unit, since, pace, 10, "start after a restart in a pause")


def test_scenario_restart_during_a_solar_charge(unit):
    """"Nova restarts during a solar charge": no current above 6 A, `$FS`, the mode still Solar, and a start only after
    a steady surplus."""
    relay = unit["relay"]
    mark = _now(unit)
    _restart(unit)
    restarted = _now(unit)
    fs = relay.wait("FS", mark, 30)
    s = _wait(unit, lambda s: s["link"] == "up" and _paused_for_sun(s), "Nova's pause after the restart", 60)
    assert s["solar"]["state"] in ("waiting", "no_data"), _brief(s)
    before = [b for _, b in relay.commands(mark, fs)]
    assert not [b for b in before if b.startswith("SC ") and b.endswith(" V") and b not in ("SC 6 V", "SC 10 V")], before
    # 10 A was the current in force, which the old process may have sent once more; the new one asks for 6 at most.
    new = [b for _, b in relay.commands(mark)]
    new = new[new.index("GV"):] if "GV" in new else new
    assert not [b for b in new if b.startswith("SC ") and b != "SC 6 V"], new

    # The plant went on through the restart: the sun is there since before the boot.
    pace = Pace(unit)
    fe = relay.wait("FE", restarted, 130)
    delay_s = _guest_s(restarted, fe, pace)
    _figures("restart during a charge", {"fe_after_restart_s": round(delay_s, 1)})
    assert delay_s >= 75, f"`$FE` {delay_s:.1f} s after the unit answered again"
    _wait(unit, _charging(10), "the solar charge again", 30)
    assert _asks(unit, fs)[1:].count("FE") == 1 and "SB" not in _asks(unit, mark), _frames(unit, mark)


# --- battery first --------------------------------------------------------------------------------------------------

def test_scenario_battery_first_and_a_battery_that_yields(unit):
    """"Car charging when the battery wants power": the battery takes less as the car takes more and keeps the grid at
    0 W; with battery first the current falls at each reading down to 6 A, then the hold pauses the charge."""
    relay = unit["relay"]

    def charging_battery(amps):
        return ((BATTERY_POWER, -(SUN_W - round(VOLTS * amps))),)

    _meter(unit, -SUN_W, also=charging_battery)
    # Two readings 5 s apart before the battery is needed.
    wait_until(lambda: (try_state(unit) or {}).get("solar", {}).get("battery_power_w") is not None, timeout_s=20,
               what="the battery power live")
    since = _now(unit)
    _put(unit, battery="battery_first")
    # The grid meter shows the 100 W that 10 A leave: the reserve takes the current to 9 A.
    relay.wait("SC 9 V", since, 15)
    _wait(unit, _charging(9), "battery first, 9 A", 20)

    def yields(amps):
        return ((POWER, 0), (BATTERY_POWER, -(SUN_W - round(VOLTS * amps))))

    yielded, pace = _meter(unit, 0, also=yields, topic=UNUSED)
    at6 = relay.wait("SC 6 V", yielded, 30)
    s = _wait(unit, _charging(6, "holding"), "the hold at 6 A", 15)
    assert s["solar"]["grid_power_w"] == 0 and s["solar"]["battery_power_w"] < 0, _brief(s)
    steps = [b for b in _frames(unit, yielded) if b.startswith("SC ")]
    amps = [int(b.split()[1]) for b in steps]
    assert amps == sorted(amps, reverse=True) and {8, 7, 6} <= set(amps), steps
    # The hold starts once the highest current around a reading is 6 A: the 7 A before stays in it for 7 s.
    _pause_after_hold(unit, at6, pace, "battery first yields", late_s=11)


# --- solar power for the car ----------------------------------------------------------------------------------------

def test_scenario_solar_power_for_the_car(unit):
    """"Steady power", "Less power", "Nothing for the car" and "Battery first stored": the charge follows the published
    value while the grid meter imports."""
    relay = unit["relay"]
    value = [3000]
    _meter(unit, 1000, also=lambda amps: ((SOLAR_POWER, value[0]),))
    mark = _now(unit)
    _put(unit, reference="solar_power", battery="battery_first")
    s = _wait(unit, lambda s: s["solar"]["solar_power_w"] == 3000, "the solar power", 20)
    assert _paused_for_sun(s) and s["solar"]["grid_power_w"] > 0, _brief(s)
    # The same value on a fresh input, for the start's own timing.
    since, pace = _meter(unit, 1000, also=lambda amps: ((SOLAR_POWER, value[0]),))
    _start(unit, mark, pace, 13, "solar power for the car", low_s=89, high_s=115)

    since, pace = _now(unit), Pace(unit)
    value[0] = 2000
    at = relay.wait("SC 8 V", since, 15)
    assert _guest_s(since, at, pace) <= 5, at - since
    _wait(unit, _charging(8), "8 A for 2000 W", 15)

    since, pace = _now(unit), Pace(unit)
    value[0] = -900
    relay.wait("SC 6 V", since, 15)
    s = _wait(unit, _charging(6, "holding"), "nothing for the car", 15)
    assert s["solar"]["solar_power_w"] == -900, _brief(s)
    _pause_after_hold(unit, since, pace, "solar power below zero")


# --- no vehicle -------------------------------------------------------------------------------------------------

def _flash(unit, name: str) -> tuple[int, bytes]:
    offset, size = nvs_row()
    out = _artifacts() / f"{name}.bin"
    assert _control(unit["emu_ctl"], f"read-region {offset:#x} {size:#x} {out}") == "ok", "read-region"
    data = out.read_bytes()
    assert len(data) == size, len(data)
    return stats(unit)["flash"]["ops"], data


def test_scenario_sun_comes_and_goes_without_a_vehicle(unit):
    """"No vehicle yet", "Relay cycles without a car" and "Solar charging writes nothing by itself", with battery first:
    mode Solar chosen without a vehicle pauses at once; no start while the battery takes the whole surplus, then one
    start and one pause as the sun comes and goes, `$SC n V` the only other command; `flash.ops` and the `nvs` bytes
    are unchanged over all of it, more than the 300 s of a periodic save."""
    relay = unit["relay"]
    battery = [-SUN_W]

    def also(amps):
        return ((BATTERY_POWER, battery[0]),)

    def takes_all():
        battery[0] = -SUN_W
        return _meter(unit, 0, also=also)

    def full():
        battery[0] = 0
        return _meter(unit, -SUN_W, also=also)

    takes_all()
    _put(unit, battery="battery_first")
    # Unplugged while the controller is awake: asleep it reports no vehicle, and the meter would close the session, a
    # store of its own, at the first `$FE` of the window.
    _mode(unit, "normal")
    _wait(unit, lambda s: s["status"]["kind"] == "charging", "a charge in mode Normal", 60)
    stores = emu_log(unit).count("config: store Energy ok=true")
    sim_post(unit, "/api/ev/disconnect")
    wait_until(lambda: emu_log(unit).count("config: store Energy ok=true") > stores, timeout_s=30,
               what="the session closed and saved")
    # "No vehicle yet": the pause comes at once, not after the hold.
    chosen = _now(unit)
    _mode(unit, "solar")
    relay.wait("FS", chosen, 10)
    s = try_state(unit)
    assert s is None or (_cap(s) == 0 and s["solar"]["hold_left_ms"] is None), _brief(s)
    _wait(unit, lambda s: _paused_for_sun(s) and s["solar"]["state"] == "waiting"
          and s["measurements"]["current_ma"]["value"] == 0, "waiting without a vehicle", 60)
    # What the mode command stores is written by now.
    wait_uptime(unit, stats(unit)["uptime_ms"] + 10_000)

    start_ms = stats(unit)["uptime_ms"]
    mark = _now(unit)
    ops, nvs = _flash(unit, "nvs-before")
    since, _ = takes_all()
    _no_start(unit, since, 100)

    since, pace = full()
    _start_without_vehicle(unit, since, pace, "start without a vehicle")
    battery[0] = 0
    since, pace = _meter(unit, -CLOUD_W, also=also)
    relay.wait("SC 6 V", since, 10)
    _wait(unit, lambda s: _cap(s) == 6000 and s["solar"]["state"] == "holding", "the hold", 10)
    _pause_after_hold(unit, since, pace, "cloud without a vehicle")

    # Longer than the 300 s of a periodic save: one would show.
    since, _ = takes_all()
    _no_start(unit, since, max(0, (start_ms + 320_000 - stats(unit)["uptime_ms"]) / 1000))

    ops_after, nvs_after = _flash(unit, "nvs-after")
    frames = _frames(unit, mark)
    lived_s = (stats(unit)["uptime_ms"] - start_ms) / 1000
    _figures("without a vehicle",
             {"guest_s": round(lived_s), "fe": frames.count("FE"), "fs": frames.count("FS"), "flash_ops": ops_after - ops})
    assert lived_s >= 320
    assert [b for b in frames if b in ASKS] == ["FE", "FS"], frames
    assert all(b in ("FE", "FS") or (b.startswith("SC ") and b.endswith(" V")) for b in frames), frames
    assert ops_after == ops, f"{ops_after - ops} flash operations"
    assert nvs_after == nvs, "the nvs partition changed"


def _start_without_vehicle(unit, since_ms: float, pace: Pace, name: str) -> None:
    """`_start` for a controller with no vehicle: 9 A offered, the status "disconnected"."""
    fe = unit["relay"].wait("FE", since_ms, 130)
    delay_s = _guest_s(since_ms, fe, pace)
    _figures(name, {"fe_after_first_sun_s": round(delay_s, 1)})
    assert 89 <= delay_s <= 101, f"`$FE` {delay_s:.1f} s after the first good value"
    sc = [b for _, b in unit["relay"].commands(since_ms, fe) if b.startswith("SC ")]
    assert sc and sc[-1] == "SC 9 V", sc
    # Without a vehicle the status is "disconnected" before the controller wakes: "following" is what tells it woke.
    s = _wait(unit, lambda s: s["status"]["kind"] == "disconnected" and s["solar"]["state"] == "following",
              "9 A offered", 30)
    assert _cap(s) == 9000 and s["limits"]["permitted_ma"] == 9000, _brief(s)
