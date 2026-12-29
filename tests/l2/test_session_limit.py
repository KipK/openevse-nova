"""L2: the session limit on the full chain (change m2-session-limits, tasks 5.1 and 5.2; spec `session-limits`, design D4,
D4b, D5), on `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator
simulator, a vehicle charging). One three-phase unit at 32 A, tests in file order.

- 5.1: a limit of 300 s set through the API is reached (`$FS`, gate `session_limit`), the unplug ends it and the next
  plug-in charges by itself.
- 5.2 in progress: a limit of 7200 s goes through a restart of Nova alone (installer restart, the meter flushed), then
  a power cut of both: it is there after each boot, and counts on from the stored session, at most 300 s behind.
- 5.2 reached: a limit of 1000 Wh is restarted the moment it is reached (the restart waits for its store), then goes
  through a power cut of both: still reached, no `$FE`, the boot lock released asleep, the car leaves, the next charges.
  An energy limit at 3 x 230 V x 31 A is reached in about 170 s, against 300 s for the shortest time limit.

A power cut of both: esp-emu is held in reset (`en low`) while the relay reboots the controller (boot lock back, no
`$AB`, which a Nova without power does not read). The simulator has no boot: it is left awake and not charging, as a
controller just booted, and its vehicle asks again once Nova has released the lock.

A car that leaves during the pause: the simulator reads no pilot while asleep, where a real controller does and updates
its EV-connected flag (`_car_leaves`).

About 15 min: the limits count in real time. L2 evidence only: the simulator is not the controller (its boot lock is
the relay's `--augment`, which does not stop it charging), and nothing here is hardware (L3 6.3).
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1 (ci-run.sh sets all three for `nova`), esp32s3 only.
Logs in `artifacts/session-limit/`, figures in `artifacts/session-limit/figures.txt`.
"""
import json
import os
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, login, sim, stats, try_state, wait_kind
from ota_chain import NOTE_BOOT, ChainEmu, control_frames, sim_state, wait_confirmed, wait_lock_released
from test_energy_meter import FLUSH, SETTLED, _first_state_after_boot
from test_http import wait_until
from test_reset import BANNER, CHARGE_WAIT_S, RESTART, chain_unit
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

SET = "/api/v1/commands/session-limit"
CLEAR = "/api/v1/commands/clear-session-limit"
ASLEEP = 254
CONNECTED = 2  # the simulator's state with a vehicle that does not ask for charge
RESTART_REQUESTED = "restart: answer written or abandoned, restart requested"
STORED = "config: UserStored"
REACHED_WH = {"target_wh": 1000, "used_wh": 1000, "reached": True}


def _artifacts(name: str) -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "session-limit" / name


def _figures(name: str, figures: dict) -> None:
    line = f"5.x {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    _artifacts("").mkdir(parents=True, exist_ok=True)
    with _artifacts("figures.txt").open("a") as f:
        f.write(line + "\n")


@pytest.fixture(scope="module")
def unit():
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts("chain"), emu_timeout="3600s",
                    limit_ma=32_000, phases=3) as unit:
        wait_confirmed(ChainEmu(unit))  # a reset before the image mark would roll back
        wait_lock_released(ChainEmu(unit), 90)  # before the `$SB` the readings are skipped: nothing counts
        yield unit


def _state(unit) -> dict:
    s = try_state(unit)
    assert s is not None, "the unit did not answer GET state"
    return s


def _limit(unit) -> dict | None:
    return _state(unit)["session_limit"]


def _command(unit, path: str, body: dict) -> None:
    status, doc = api(unit, "POST", path, body)
    assert status == 200, (status, doc)


def _frames(unit, offset: int) -> list[str]:
    """The `$FS`, `$FE` and `$SB` Nova wrote since `offset` of its console."""
    return [body for _, body in control_frames(emu_log(unit)[offset:])]


def _charging(unit) -> None:
    sim(unit, "/api/ev/connect")
    sim(unit, "/api/ev/request_charge")
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")


def _fresh_limit(unit, body: dict) -> int:
    """A charge without a limit, then the limit `body`; returns the console offset before it."""
    _command(unit, CLEAR, {})
    _charging(unit)
    offset = len(emu_log(unit))
    _command(unit, SET, body)
    limit = _limit(unit)
    assert limit is not None and limit["reached"] is False and limit.get("used_s", limit.get("used_wh")) <= 60, limit
    return offset


def _wait_used(unit, key: str, value: int, timeout_s: float) -> int:
    def ready():
        limit = (try_state(unit) or {}).get("session_limit")
        return limit[key] if limit and limit[key] >= value else None

    return wait_until(ready, timeout_s=timeout_s, what=f"{key} of {value}", step_s=1.0)


def _wait_reached(unit, timeout_s: float) -> dict:
    def ready():
        s = try_state(unit)
        return s if s and s["session_limit"] and s["session_limit"]["reached"] else None

    return wait_until(ready, timeout_s=timeout_s, what="the limit reached", step_s=0.1)


def _wait_paused_by_the_limit(unit, by: tuple[str, ...] = ("gate",)) -> str:
    """The status follows the next state reading after `$FS`. Returns `paused_by`."""
    state = wait_until(lambda: (s := try_state(unit)) and s["link"] == "up" and s["status"]["kind"] == "paused"
                       and s["status"]["paused_by"] in by and s,
                       timeout_s=30, what=f"paused by {' or '.join(by)}", step_s=0.5)
    assert "session_limit" in state["closed_gates"], state["closed_gates"]
    return state["status"]["paused_by"]


def _assert_stays_paused(unit, offset: int, seconds: float) -> None:
    """For `seconds` (past the 30 s minimum off time when 40 or more): reached, the controller asleep, no `$FE`."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        limit, asleep = _limit(unit), sim_state(ChainEmu(unit))
        assert limit and limit["reached"] and asleep == ASLEEP, (limit, asleep)
        time.sleep(1)
    assert "FE" not in _frames(unit, offset), _frames(unit, offset)


def _car_leaves(unit) -> None:
    """The vehicle unplugs during the pause, and the limit ends. A real controller reads its pilot while asleep and
    updates its EV-connected flag (open_evse `J1772EVSEController::Update`); the simulator reads nothing while asleep, so
    its flag would say "connected" for ever. It is woken to read the unplug, and Nova, its gate closed, pauses it again;
    woken again if Nova was quicker than the simulator's 1 s step."""
    sim(unit, "/api/ev/disconnect")
    woken = [0.0]

    def ended():
        s = try_state(unit)
        if s and s["session_limit"] is None:
            return "session_limit" not in s["closed_gates"]
        if time.monotonic() - woken[0] > 10:
            sim(unit, "/api/evse/enable")
            woken[0] = time.monotonic()
        return False

    wait_until(ended, timeout_s=60, what="the limit ended by the unplug", step_s=0.5)


def _unplug_and_next_car_charges(unit) -> None:
    _car_leaves(unit)
    # A sleeping controller sees no plug-in (simulator): the gate reopens first, and wakes it.
    wait_until(lambda: sim_state(ChainEmu(unit)) != ASLEEP and _state(unit)["status"]["kind"] == "disconnected",
               timeout_s=90, what="the gate reopened and the controller awake", step_s=0.5)
    _charging(unit)  # by itself: no resume is sent
    assert _limit(unit) is None


def _power_cut(unit) -> tuple[dict, int]:
    """Both lose power (module docstring). Returns the first state of the new boot and the console offset before it."""
    banners = emu_log(unit).count(BANNER)
    assert _control(unit["emu_ctl"], "en low") == "ok", "esp-emu refused `en low`"
    assert _control(unit["relay_ctl"], "reboot lock no-ab") == "ok"
    sim(unit, "/api/ev/stop_charge")
    sim(unit, "/api/evse/enable")
    wait_until(lambda: sim_state(ChainEmu(unit)) == CONNECTED, timeout_s=30, what="the controller awake, not charging",
               step_s=0.5)
    offset = len(emu_log(unit))
    assert _control(unit["emu_ctl"], "en high") == "ok", "esp-emu refused `en high`"
    state = _first_state_after_boot(unit, banners)
    # A real power cut loses the hand-over note; recorded, since the emulator may keep RTC memory across `en low`.
    note = NOTE_BOOT.search(emu_log(unit)[offset:])
    _figures("power cut", {"hand_over_note": note and note.group(2)})
    return state, offset


# ---- 5.1 ---------------------------------------------------------------------------------------------------------

def test_scenario_300_s_reached_pauses_and_the_next_car_charges(unit):
    """Spec "Time reached" and "Next car": 300 s of charging after the command (guest time, from `/debug/stats`), then
    `$FS`, the gate `session_limit` and no `$FE`; the unplug ends the limit and the next plug-in charges."""
    t0 = stats(unit)["uptime_ms"]
    offset = _fresh_limit(unit, {"duration_s": 300})
    state = _wait_reached(unit, 420)
    seconds = (stats(unit)["uptime_ms"] - t0) / 1000
    _figures("300 s", {"set_to_reached_guest_s": round(seconds, 1)})
    assert state["session_limit"] == {"target_s": 300, "used_s": 300, "reached": True}, state["session_limit"]
    assert 298 <= seconds <= 315, seconds
    wait_until(lambda: _frames(unit, offset)[-1:] == ["FS"] and sim_state(ChainEmu(unit)) == ASLEEP, timeout_s=30,
               what="`$FS` and the controller asleep", step_s=0.5)
    _wait_paused_by_the_limit(unit)
    _assert_stays_paused(unit, offset, 40)
    _unplug_and_next_car_charges(unit)


# ---- 5.2, a limit in progress ------------------------------------------------------------------------------------

def test_scenario_limit_in_progress_across_a_restart_and_a_power_cut(unit):
    """Spec "The limit survives a restart", "Power cut during the limit". Fails when the boot forgets the saved limit
    (no limit after the restart) or the saved session (the count starts from 0 again)."""
    offset = _fresh_limit(unit, {"duration_s": 7200})
    wait_until(lambda: STORED in emu_log(unit)[offset:], timeout_s=45, what="the limit stored", step_s=0.5)
    before = _wait_used(unit, "used_s", 60, 180)

    # Nova alone: an installer restart, which saves the meter first. The controller charges on.
    banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    first = _first_state_after_boot(unit, banners)
    old = emu_log(unit)[start:]
    flush = FLUSH.search(old[:old.find(BANNER)])
    assert flush and flush.group(1, 2) == ("Asked", "true"), flush
    limit = first["session_limit"]
    assert limit and limit["target_s"] == 7200 and limit["reached"] is False, limit
    restarted = limit["used_s"]
    assert before <= restarted <= before + 20, (before, restarted)

    # It counts on, then both lose power: the count of the restart's save comes back, not the one of the cut.
    cut = _wait_used(unit, "used_s", restarted + 40, 240)
    after, offset = _power_cut(unit)
    limit = after["session_limit"]
    assert limit and limit["target_s"] == 7200 and limit["reached"] is False, limit
    restored = limit["used_s"]
    _figures("in progress", {"before_restart_s": before, "after_restart_s": restarted, "at_cut_s": cut,
                             "after_cut_s": restored})
    assert before <= restored <= before + 20, (before, restored)
    assert 20 <= cut - restored <= 300, (cut, restored)
    wait_lock_released(ChainEmu(unit), 90)
    _charging(unit)
    _wait_used(unit, "used_s", restored + 10, 150)


# ---- 5.2, a reached limit ----------------------------------------------------------------------------------------

def test_scenario_reached_limit_is_stored_before_a_restart(unit):
    """Spec "Restart after the limit was reached". An installer restart the moment the limit is reached, with the store
    held back (`/debug/config-delay` 1500 ms, under the 10 s restart bound): the limit is stored before the restart
    settles, and the new boot shows it reached, stays paused and sends no `$FE`. The request is sent on the console's
    `$FS` and usually comes before the store, so the run shows the wait; whether it did is in the figure
    `asked_before_store` (the delay is counted from a publish the test does not choose).

    A restart that lands before a state reading has shown the sleep sets no hand-over note: the new boot then shows the
    pause as a user pause, its gate closed all the same (figure `paused_by`)."""
    _fresh_limit(unit, {"energy_wh": 1000})
    started = time.monotonic()
    _wait_used(unit, "used_wh", 940, 600)
    login(unit)  # so that the restart is one request
    status, doc = api(unit, "POST", "/debug/config-delay", {"ms": 1500})
    assert status == 200, (status, doc)
    offset = len(emu_log(unit))
    # The console, not the state: `$FS` shows the moment the limit is reached.
    wait_until(lambda: " TX $FS" in emu_log(unit)[offset:], timeout_s=120, what="the limit reached", step_s=0.02)
    banners = emu_log(unit).count(BANNER)
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    first = _first_state_after_boot(unit, banners)

    console = emu_log(unit)[offset:]
    old = console[:console.find(BANNER)]
    fs, asked = old.find(" TX $FS"), old.find(RESTART_REQUESTED)
    stored, settled = old.find(STORED, fs), old.find(SETTLED)
    assert 0 <= fs and 0 <= asked, old[-2000:]
    _figures("reached", {"set_to_restarted_host_s": round(time.monotonic() - started, 1),
                         "asked_before_store": asked < stored})
    assert 0 <= stored < settled, "the reached limit was not stored before the restart:\n" + old[-2000:]

    assert first["session_limit"] == REACHED_WH, first["session_limit"]
    boot = offset + console.rfind(BANNER)
    _figures("reached, after the restart", {"paused_by": _wait_paused_by_the_limit(unit, ("gate", "user_pause"))})
    _assert_stays_paused(unit, boot, 45)


def test_scenario_reached_limit_after_a_power_cut(unit):
    """Spec "Unplugged after a power cut", design D4b: both lose power with the limit reached (the previous test's).
    Still reached, `$FS` then `$SB` with no `$FE`: the lock is released asleep. The car that asks again gets nothing;
    once it leaves, the limit ends and the next one charges by itself. No hand-over note is needed for that (whatever
    the test before left): the controller boots awake, so the pause that Nova releases and reopens is the `$FS` it sends
    in this run, not one found at the boot."""
    assert _limit(unit) == REACHED_WH, "needs the reached limit of the test before"
    first, offset = _power_cut(unit)
    assert first["session_limit"] == REACHED_WH, first["session_limit"]
    wait_until(lambda: "SB" in _frames(unit, offset), timeout_s=150, what="the lock released", step_s=0.5)
    wait_lock_released(ChainEmu(unit), 30)
    frames = _frames(unit, offset)
    assert "FE" not in frames and "FS" in frames[:frames.index("SB")], frames
    sim(unit, "/api/ev/request_charge")
    _wait_paused_by_the_limit(unit)
    _assert_stays_paused(unit, offset, 15)
    _unplug_and_next_car_charges(unit)
