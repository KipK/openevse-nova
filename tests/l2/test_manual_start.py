"""L2: the start of each charge by hand on the full chain (change `m5-manual-start`, tasks 6.1 and 6.2; spec
`manual-start`, design D2, D4, D11): `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay
`--augment`, the OpenEVSE_Emulator simulator), a unit of its own per test, the option turned on during the first charge.

Oracles: Nova's frames at the relay (`$FS`, `$FE`, `$SB`, `$SC`), then the state document.

The simulator reads no pilot while asleep, where a real controller does: a plug-in or an unplug during Nova's pause
wakes it once so that it reads the car, and Nova pauses it again (`_plug_in`, `_unplug`).

Power:
- `_power_cut`: both lose their supply. esp-emu is held in reset (`en low`) while the relay reboots the controller
  (boot lock back, no `$AB`); `en high` boots Nova as from power-on;
- `_dip`: Nova alone, the same way, the controller untouched;
- `_new_process`: Nova alone, the emulator process ends and another one boots the flash it left.

L2 evidence only: the simulator is not the controller (its boot lock is the relay's, which does not stop it charging),
and a reset of the emulator is not a loss of supply (the reset cause on the board is L3, task 8.4). Needs
NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1, esp32s3 only. Logs in `artifacts/manual-start/`.
"""
import os
import re
import time
from pathlib import Path

import pytest

from console_support import api, bodies, emu_log, relay_len, relay_text, sim, try_state, wait_kind
from http_input_support import HttpPub, issue, sources
from ota_chain import ChainEmu, relay_state, sim_state, wait_confirmed, wait_lock_released
from shedding_support import POWER, put_shedding
from test_energy_meter import _first_state_after_boot
from test_http import wait_until
from test_reset import BANNER, CHARGE_WAIT_S, RESTART, chain_unit
from test_session_history import _wait_guest_ms
from test_smoke_chain import _control, _spawn, _stop, _wait_relay_connected

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

WAKE = "/api/v1/installer/wake"
RESUME = "/api/v1/commands/resume"
ASLEEP = 254
RUN_FRAMES = ("FS", "FD", "FE", "SB")
RESET_CAUSE = re.compile(r"reset cause: (\d+) ")  # 1 power-on, 3 software, 7 watchdog, 15 brown-out
STORED = "config: UserStored"


@pytest.fixture
def unit(request):
    """A unit charging with the option on: turned on during the charge, which goes on."""
    name = request.node.name.removeprefix("test_scenario_")
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "manual-start" / name
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), workdir, emu_timeout="1800s") as unit:
        wait_confirmed(ChainEmu(unit))  # a reset before the image mark would roll back
        wait_lock_released(ChainEmu(unit), 90)
        wait_kind(unit, "charging", CHARGE_WAIT_S, "the first charge")
        body = {"wake_vehicle": False, "short_charge": False, "manual_start": True}
        assert api(unit, "PUT", WAKE, body, session=True) == (200, body)
        yield unit


# ---- the wire --------------------------------------------------------------------------------------------------------

def _sent(unit, start: int = 0) -> list[str]:
    return bodies(relay_text(unit, start))


def _run_frames(unit, start: int) -> list[str]:
    return [b for b in _sent(unit, start) if b in RUN_FRAMES]


def _wait_frame(unit, start: int, body: str, timeout_s: float = 90) -> None:
    wait_until(lambda: body in _sent(unit, start), timeout_s=timeout_s, what=f"`${body}`", step_s=0.2)


def _asleep(unit) -> bool:
    return sim_state(ChainEmu(unit)) == ASLEEP


def _wait_state(unit, check, what: str, timeout_s: float = 60) -> dict:
    last: list = [None]

    def ready():
        s = try_state(unit)
        last[0] = s and (s["status"], s["closed_gates"], s["vehicle_connected"], s["link"], s["shedding"])
        return s if s and s["link"] == "up" and check(s) else None

    try:
        return wait_until(ready, timeout_s=timeout_s, what=what, step_s=0.3)
    except AssertionError as e:
        raise AssertionError(f"{e}; last seen: {last[0]}") from None


# ---- the car ---------------------------------------------------------------------------------------------------------

def _wake_until(unit, check, what: str) -> dict:
    """Waits for a state, waking the sleeping simulator every few seconds so that it reads its pilot."""
    woken = [0.0]

    def ready():
        s = try_state(unit)
        if s and s["link"] == "up" and check(s):
            return s
        if time.monotonic() - woken[0] > 8:
            sim(unit, "/api/evse/enable")
            woken[0] = time.monotonic()
        return None

    return wait_until(ready, timeout_s=60, what=what, step_s=0.5)


def _unplug(unit) -> None:
    sim(unit, "/api/ev/disconnect")
    _wake_until(unit, lambda s: s["vehicle_connected"] is False and "manual_start" in s["closed_gates"],
                "the unplug seen and the start ended")
    wait_until(lambda: _asleep(unit), timeout_s=30, what="Nova's pause without a car", step_s=0.3)


def _waiting(unit, timeout_s: float = 60) -> dict:
    """Paused by Nova for the missing start and nothing else, with a car."""
    return _wait_state(unit, lambda s: s["status"] == {"kind": "paused", "paused_by": "gate", "fault_state": None}
                       and s["closed_gates"] == ["manual_start"] and s["vehicle_connected"] is True,
                       "the car waiting for its start", timeout_s)


def _plug_in(unit) -> None:
    """A car is plugged in during Nova's pause: the controller reads it, Nova keeps it asleep."""
    sim(unit, "/api/ev/connect")
    _wake_until(unit, lambda s: s["vehicle_connected"] is True, "the car seen")
    wait_until(lambda: _asleep(unit), timeout_s=30, what="Nova's pause with the car", step_s=0.3)
    sim(unit, "/api/ev/request_charge")
    _waiting(unit)


def _stays_waiting(unit, start: int, guest_ms: int = 40_000) -> None:
    """For longer than the minimum off time: no `$FE` since `start`, the controller asleep."""
    _wait_guest_ms(unit, guest_ms)
    assert "FE" not in _sent(unit, start), _run_frames(unit, start)
    assert _asleep(unit)
    _waiting(unit)


def _resume(unit) -> None:
    status, doc = api(unit, "POST", RESUME, {})
    assert status == 200, (status, doc)


def _started(unit, start: int, timeout_s: float = 90) -> None:
    """One `$FE` since `start`, with the full current set before it and no `$FD`, and the car charges."""
    _wait_frame(unit, start, "FE", timeout_s)
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    sent = _sent(unit, start)
    assert sent.count("FE") == 1 and "FD" not in sent, _run_frames(unit, start)
    every = _sent(unit)
    last_fe = len(every) - 1 - every[::-1].index("FE")
    assert [b for b in every[:last_fe] if b.startswith("SC ")][-1] == "SC 16 V", every[:last_fe][-20:]


def _new_car_started(unit) -> None:
    """The counted charge ends with its unplug; the next car is started by hand, and the start is stored."""
    _unplug(unit)
    _plug_in(unit)
    _wait_guest_ms(unit, 31_000)  # the minimum off time: the `$FE` follows the start at once
    start, offset = relay_len(unit), len(emu_log(unit))
    _resume(unit)
    _started(unit, start)
    wait_until(lambda: STORED in emu_log(unit)[offset:], timeout_s=10, what="the start stored", step_s=0.2)


# ---- power -----------------------------------------------------------------------------------------------------------

def _boot(unit, banners: int) -> str:
    """The unit answers again: the console of the new boot."""
    _first_state_after_boot(unit, banners)
    text = emu_log(unit)
    return text[text.rfind(BANNER):]


def _dip(unit) -> str:
    """Nova alone loses its supply."""
    banners = emu_log(unit).count(BANNER)
    assert _control(unit["emu_ctl"], "en low") == "ok", "esp-emu refused `en low`"
    assert _control(unit["emu_ctl"], "en high") == "ok", "esp-emu refused `en high`"
    return _boot(unit, banners)


def _new_process(unit) -> str:
    """Nova alone loses its supply, as a new emulator process on the flash of the old one: nothing of RAM or RTC memory
    is left. The controller (relay and simulator) goes on."""
    old = Path(unit["emu_cmd"][unit["emu_cmd"].index("--firmware") + 1])
    left = unit["workdir"] / f"left-{len(list(unit['workdir'].glob('left-*.bin')))}.bin"
    assert _control(unit["emu_ctl"], "en low") == "ok", "esp-emu refused `en low`"
    assert _control(unit["emu_ctl"], f"read-region 0 {old.stat().st_size:#x} {left}", 60) == "ok"
    _stop(unit["procs"][0])
    wait_until(lambda: "esp=up" not in _control(unit["relay_ctl"], "status"), timeout_s=30,
               what="the relay without its unit", step_s=0.2)
    command = [str(left) if part == str(old) else part for part in unit["emu_cmd"]]
    log = unit["workdir"] / f"emu-{left.stem}.log"
    unit["emu_cmd"], unit["emu_log"] = command, log
    unit["procs"][0] = unit["emu"] = _spawn(command, log, env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})
    wait_until(lambda: _control(unit["emu_ctl"], "en low") == "ok", timeout_s=30, what="the control port", step_s=0.2)
    _wait_relay_connected(unit["relay_ctl"], 60)
    assert _control(unit["emu_ctl"], "en high") == "ok", "esp-emu refused `en high`"
    # Held in reset until here: the banner of this log is the boot with the controller on the line.
    wait_until(lambda: "Link(Up)" in emu_log(unit), timeout_s=120, what="the RAPI link up", step_s=0.5)
    wait_until(lambda: try_state(unit), timeout_s=60, what="the unit to answer", step_s=0.5)
    return emu_log(unit)


def _power_cut(unit, while_off=None) -> str:
    """Both lose power (module docstring). The controller comes back awake, not charging, its boot lock shown."""
    banners = emu_log(unit).count(BANNER)
    assert _control(unit["emu_ctl"], "en low") == "ok", "esp-emu refused `en low`"
    assert _control(unit["relay_ctl"], "reboot lock no-ab") == "ok"
    sim(unit, "/api/ev/stop_charge")
    if while_off:
        while_off()
    sim(unit, "/api/evse/enable")
    wait_until(lambda: not _asleep(unit), timeout_s=30, what="the controller awake", step_s=0.5)
    assert _control(unit["emu_ctl"], "en high") == "ok", "esp-emu refused `en high`"
    return _boot(unit, banners)


def _cause(console: str) -> str:
    return RESET_CAUSE.search(console).group(1)


# ---- 6.1 -------------------------------------------------------------------------------------------------------------

def test_scenario_plugged_in_car_waits_until_started(unit):
    """"Turned on during a charge", "Plugged in", "No start in advance", "Start from the page", "Next car", "Long press"
    and "Front button"."""
    start = relay_len(unit)
    _wait_guest_ms(unit, 10_000)
    assert "FS" not in _sent(unit, start) and wait_kind(unit, "charging", 10), _run_frames(unit, start)

    _unplug(unit)
    assert "FS" in _sent(unit, start), _run_frames(unit, start)
    start = relay_len(unit)
    status, doc = api(unit, "POST", RESUME, {})
    assert (status, doc["error"]["code"]) == (409, "gate_closed") and "manual_start" in doc["error"]["gates"], doc

    _plug_in(unit)
    _stays_waiting(unit, start)
    _resume(unit)
    _started(unit, start, 10)

    _unplug(unit)
    start = relay_len(unit)
    _plug_in(unit)
    assert _control(unit["relay_ctl"], "inject esp $AN 1") == "ok"
    _stays_waiting(unit, start)
    assert _control(unit["relay_ctl"], "inject esp $AN 0") == "ok"
    _started(unit, start, 10)


# ---- 6.2 -------------------------------------------------------------------------------------------------------------

def test_scenario_power_cut_during_a_started_charge(unit):
    """"Power cut during a started charge": it charges again after the minimum off time, without any action."""
    _new_car_started(unit)
    start = relay_len(unit)
    console = _power_cut(unit)
    assert _cause(console) == "1", console[:2000]
    _wait_frame(unit, start, "SB")
    sim(unit, "/api/ev/request_charge")
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the started charge after the cut")
    _wait_guest_ms(unit, 10_000)
    frames = _run_frames(unit, start)
    # Whatever was sent at boot, the controller is left enabled: the last `$FS` is followed by a `$FE`.
    assert "FD" not in frames and [f for f in frames if f in ("FS", "FE")][-1:] != ["FS"], frames
    assert not _asleep(unit) and try_state(unit)["closed_gates"] == [], frames


def test_scenario_power_cut_while_waiting(unit):
    """"Power cut while waiting": `$FS`, then `$SB`, no `$FE`, and Start is possible."""
    _unplug(unit)
    _plug_in(unit)
    start = relay_len(unit)
    _power_cut(unit)
    # Paused under the boot lock, the car is not taken for absent. The simulator still reports it there; a real
    # controller does not, and it is then unknown (L1, `scenario_asleep_under_the_boot_lock`).
    _wait_state(unit, lambda s: s["status"]["kind"] == "paused" and s["vehicle_connected"] is not False,
                "the pause, the car not absent", 20)
    assert relay_state(ChainEmu(unit))["locked"] == "1"
    _wait_frame(unit, start, "SB")
    sim(unit, "/api/ev/request_charge")
    _stays_waiting(unit, start, 15_000)
    frames = _run_frames(unit, start)
    assert frames.index("FS") < frames.index("SB") and "FE" not in frames, frames
    _resume(unit)
    _started(unit, start, 10)


def test_scenario_unplugged_during_the_cut(unit):
    """"Unplugged during the cut": the start ends once the car is known absent, and the next one waits."""
    _new_car_started(unit)
    start = relay_len(unit)
    _power_cut(unit, lambda: sim(unit, "/api/ev/disconnect"))
    _wait_frame(unit, start, "SB")
    _wait_state(unit, lambda s: s["vehicle_connected"] is False and "manual_start" in s["closed_gates"],
                "the start ended", 90)
    wait_until(lambda: _asleep(unit), timeout_s=60, what="Nova's pause without a car", step_s=0.3)
    start = relay_len(unit)
    _plug_in(unit)
    _stays_waiting(unit, start)


def test_scenario_nova_alone_restarts_right_after_a_start(unit):
    """"Power cut during a started charge" for Nova alone, the start just accepted: the charge goes on."""
    _unplug(unit)
    _plug_in(unit)
    _wait_guest_ms(unit, 31_000)
    start, offset = relay_len(unit), len(emu_log(unit))
    _resume(unit)
    wait_until(lambda: STORED in emu_log(unit)[offset:], timeout_s=10, what="the start stored", step_s=0.05)
    console = _dip(unit)
    assert _cause(console) == "1", console[:2000]
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the started charge after the restart")
    _wait_guest_ms(unit, 10_000)
    frames = _run_frames(unit, start)
    assert frames.count("FE") >= 1 and "FS" not in frames and "FD" not in frames, frames
    assert try_state(unit)["closed_gates"] == []


# ---- a started charge held by load shedding (D11) --------------------------------------------------------------------

def _meter_over_http(unit) -> HttpPub:
    """Load shedding on a meter over HTTP, `stop` without a reading: silent, it holds the started charge."""
    issue(unit)
    sources(unit, ("grid_power",))
    return HttpPub(unit)


def _held(unit) -> None:
    """Paused by load shedding alone, the controller asleep."""
    _wait_state(unit, lambda s: s["shedding"]["fallback"] == "stop" and s["status"]["kind"] == "paused",
                "the charge held by load shedding")
    wait_until(lambda: _asleep(unit), timeout_s=30, what="the controller asleep", step_s=0.3)
    assert "manual_start" not in try_state(unit)["closed_gates"]


def _shed(unit) -> None:
    put_shedding(unit, {"enabled": True, "power_limit_w": 9000, "current_limit_ma": None, "refresh_delay_s": 10,
                        "fallback": "stop", "rise_filter_s": 0})
    _held(unit)


def _room(unit, pub: HttpPub, start: int) -> None:
    """Room again: the one `$FE` of the resume rules, without any action."""
    def resumed():
        pub.send(POWER, 0)
        return "FE" in _sent(unit, start)

    wait_until(resumed, timeout_s=120, what="`$FE` once there is room", step_s=2)
    sim(unit, "/api/ev/request_charge")

    def charging():
        pub.send(POWER, 0)
        s = try_state(unit)
        return s and s["status"]["kind"] == "charging"

    wait_until(charging, timeout_s=CHARGE_WAIT_S, what="charging", step_s=2)
    assert _sent(unit, start).count("FE") == 1, _run_frames(unit, start)


def test_scenario_held_by_load_shedding_through_restarts_of_nova_alone(unit):
    """A restart by request (the hand-over note, cause 3), then "Dip during a load shedding stop" as a new emulator
    process (cause 1, no note): each time one `$FE` once there is room."""
    _new_car_started(unit)
    pub = _meter_over_http(unit)
    _shed(unit)

    start, banners = relay_len(unit), emu_log(unit).count(BANNER)
    assert api(unit, "POST", RESTART, {}, session=True) == (202, {})
    console = _boot(unit, banners)
    assert _cause(console) == "3" and "boot: hand-over note valid" in console, console[:2000]
    _wait_guest_ms(unit, 20_000)
    assert "FE" not in _sent(unit, start), _run_frames(unit, start)
    _room(unit, pub, start)

    wait_confirmed(ChainEmu(unit))
    _held(unit)  # the reports stopped
    start = relay_len(unit)
    console = _new_process(unit)
    assert _cause(console) == "1" and "boot: hand-over note none" in console, console[:2000]
    _wait_guest_ms(unit, 20_000)
    assert "FE" not in _sent(unit, start) and _asleep(unit), _run_frames(unit, start)
    assert try_state(unit)["status"]["paused_by"] != "user_pause", try_state(unit)["status"]
    _room(unit, pub, start)


def test_scenario_dip_after_a_cut_under_the_boot_lock(unit):
    """"Dip after a cut, under the boot lock": Nova's own `$FS` under the lock explains the sleep."""
    _new_car_started(unit)
    pub = _meter_over_http(unit)
    _shed(unit)
    wait_confirmed(ChainEmu(unit))
    start = relay_len(unit)
    _power_cut(unit)
    _wait_frame(unit, start, "FS", 30)
    wait_until(lambda: _asleep(unit), timeout_s=20, what="the locked controller asleep", step_s=0.2)
    assert relay_state(ChainEmu(unit))["locked"] == "1"
    start = relay_len(unit)
    console = _dip(unit)
    assert _cause(console) == "1" and relay_state(ChainEmu(unit))["locked"] == "1", console[:2000]
    _wait_state(unit, lambda s: s["status"]["kind"] == "paused", "the pause read")
    assert try_state(unit)["status"]["paused_by"] != "user_pause", try_state(unit)["status"]
    _room(unit, pub, start)
