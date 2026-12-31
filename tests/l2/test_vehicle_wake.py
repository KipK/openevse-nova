"""L2, m3-disable-while-paused 3.4. One ESP32-S3 chain per case, real guest timers.

The simulator keeps its last connection and relay flags while asleep. Pause it in B, where
the vehicle is present and the relay open. Only the plug-in test needs synthetic
pilot readings. The simulator cannot tell whether a real car will wake.
"""
import os
from pathlib import Path

import pytest

from console_support import api, emu_log, plug_and_charge, sim, state, wait_kind
from ota_chain import ARTIFACTS, ChainEmu, sim_state, tx_stamps, wait_lock_released
from test_console_chain import _user_resume
from test_energy_meter import _first_state_after_boot
from test_http import wait_until
from test_reset import BANNER, CHARGE_WAIT_S, chain_unit
from test_scenarios import SAME_TURN_MS
from test_schedule import PAUSE, _command, _put_schedule, _set_mode, _wait_state, _waiting
from test_session_history import _wait_guest_ms
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

WAKE = "/api/v1/installer/wake"
ASLEEP, DISABLED = 0xFE, 0xFF


@pytest.fixture
def unit(request):
    """A fresh plug-in in B. Going from charging to B without unplugging would mean 'finished'."""
    workdir = ARTIFACTS / "vehicle-wake" / request.node.name.removeprefix("test_scenario_")
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), workdir, emu_timeout="900s") as unit:
        wait_lock_released(ChainEmu(unit), 90)
        _wait_state(unit, lambda s: s["status"]["kind"] == "charging" and s["energy"]["session_open"],
                    CHARGE_WAIT_S, "the initial charge")
        sim(unit, "/api/ev/disconnect")
        _wait_state(unit, lambda s: s["vehicle_connected"] is False and not s["energy"]["session_open"],
                    45, "the previous session closed")
        sim(unit, "/api/ev/connect")
        _wait_state(unit, lambda s: s["status"]["kind"] == "connected" and s["energy"]["session_open"],
                    30, "the new vehicle in B")
        yield unit


def _options(unit, *, wake=False, short=False):
    body = {"wake_vehicle": wake, "short_charge": short, "manual_start": False}
    assert api(unit, "PUT", WAKE, body, session=True) == (200, body)


def _offer(unit) -> int:
    """Pause in B and offer the charge again. Return the console offset before the offer."""
    _command(unit, PAUSE, {})
    wait_kind(unit, "paused", 30)
    mark = len(emu_log(unit))
    _user_resume(unit)
    wait_kind(unit, "connected", 30)
    return mark


def _frames(unit, mark):
    return tx_stamps(emu_log(unit)[mark:])


def _run_frames(unit, mark):
    return [body for _, body in _frames(unit, mark) if body in ("FS", "FD", "FE")]


def _switch_off(unit) -> int:
    _options(unit, wake=True)
    mark = _offer(unit)
    wait_until(lambda: sim_state(ChainEmu(unit)) == DISABLED, timeout_s=180,
               what="the controller switched off after the first failed start", step_s=0.5)
    s = _wait_state(unit, lambda s: s["vehicle_wake"] == "waking" and s["vehicle_connected"] is None,
                    10, "the wake with presence unknown")
    assert s["status"]["paused_by"] == "resuming" and s["energy"]["session_open"], s
    assert _run_frames(unit, mark) == ["FE", "FS", "FD"]
    return mark


def test_scenario_vehicle_that_never_starts(unit):
    mark = _switch_off(unit)
    s = _wait_state(unit, lambda s: s["vehicle_wake"] == "no_answer", 360, "both tries exhausted")
    assert s["status"]["kind"] == "connected" and sim_state(ChainEmu(unit)) == 2, s
    _wait_guest_ms(unit, 10_000)
    assert _run_frames(unit, mark) == ["FE", "FS", "FD", "FE", "FS", "FD", "FE"]
    frames = _frames(unit, mark)
    tries = [i for i, (_, body) in enumerate(frames) if body == "FD"]
    for i, duration in zip(tries, (10_000, 30_000)):
        assert frames[i - 1][1] == "GS", frames
        j = next(j for j in range(i + 1, len(frames)) if frames[j][1] == "FE")
        assert frames[j - 1][1] == "SC 16 V", frames
        assert frames[j][0] - frames[i][0] >= duration - SAME_TURN_MS, frames


def test_scenario_vehicle_woken_by_first_try(unit):
    mark = _switch_off(unit)
    sim(unit, "/api/ev/request_charge")
    s = wait_kind(unit, "charging", 45)
    assert s["vehicle_wake"] is None and s["vehicle_connected"] is True, s
    assert _run_frames(unit, mark) == ["FE", "FS", "FD", "FE"]


def test_scenario_pause_during_switch_off(unit):
    mark = _switch_off(unit)
    _command(unit, PAUSE, {})
    _wait_guest_ms(unit, 15_000)
    s = state(unit)
    assert s["status"]["paused_by"] == "user_pause" and s["vehicle_wake"] is None, s
    assert sim_state(ChainEmu(unit)) == ASLEEP
    assert _run_frames(unit, mark) == ["FE", "FS", "FD", "FS"]


def test_scenario_crash_during_switch_off(unit):
    mark = _switch_off(unit)
    banners = emu_log(unit).count(BANNER)
    assert _control(unit["emu_ctl"], "reset") == "ok"
    _first_state_after_boot(unit, banners)
    s = wait_kind(unit, "paused", 60)
    assert s["status"]["paused_by"] == "user_pause" and s["vehicle_wake"] is None, s
    _wait_guest_ms(unit, 40_000)  # past the new boot's minimum off time
    assert sim_state(ChainEmu(unit)) == ASLEEP
    assert _run_frames(unit, mark) == ["FE", "FS", "FD", "FS"]
    sim(unit, "/api/ev/request_charge")
    _user_resume(unit)
    wait_kind(unit, "charging", 45)
    assert _run_frames(unit, mark) == ["FE", "FS", "FD", "FS", "FE"]


def test_scenario_short_charge_while_waiting_for_a_slot(unit):
    _options(unit, short=True)
    _put_schedule(unit, (22 * 60, 6 * 60))
    _set_mode(unit, "scheduled")
    _waiting(unit)  # chain_unit has no time server, so no slot can start
    sim(unit, "/api/ev/disconnect")
    # In sleep the simulator still reports the previous B flag. Supply two
    # readings of absence. Its next real $GS will show the new plug-in.
    def absent():
        assert _control(unit["relay_ctl"], "inject esp $AT fe 01 16 0000") == "ok"
        return not state(unit)["energy"]["session_open"]

    wait_until(absent, timeout_s=15, what="the unplug confirmed while asleep", step_s=0.3)
    mark = len(emu_log(unit))
    plug_and_charge(unit)
    s = wait_kind(unit, "charging", 100)
    assert s["mode"] == "scheduled" and s["schedule"]["in_slot"] is not True, s
    assert s["requested"]["current_ma"] == 8_000, s
    assert s["vehicle_wake"] == "short" and s["limits"]["permitted_ma"] == 8_000, s
    assert sim(unit, "/api/evse/status", "GET")["current_capacity"] == 8
    _waiting(unit, 75)
    assert _run_frames(unit, mark) == ["FE", "FS"]
    frames = _frames(unit, mark)
    start, stop = [ms for ms, body in frames if body in ("FE", "FS")]
    assert 30_000 - SAME_TURN_MS <= stop - start < 45_000, frames
    enable = next(i for i, (_, body) in enumerate(frames) if body == "FE")
    assert enable > 0 and frames[enable - 1][1] == "SC 8 V", frames
    # Before Nova reads the plug-in, the sleeping controller still gets the full current.
    bodies = [body for _, body in frames]
    short = bodies[bodies.index("SC 8 V"):bodies.index("FS")]
    assert all(body == "SC 8 V" for body in short if body.startswith("SC ")), frames


def test_scenario_both_options_off(unit):
    options = {"wake_vehicle": False, "short_charge": False, "manual_start": False}
    assert api(unit, "GET", WAKE, session=True) == (200, options)
    mark = _offer(unit)
    _wait_guest_ms(unit, 75_000)
    s = state(unit)
    assert s["vehicle_wake"] is None and s["status"]["kind"] == "connected", s
    assert _run_frames(unit, mark) == ["FE"]
