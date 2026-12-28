"""L2: mode Scheduled and Boost on the full chain (change m2-schedule-boost, tasks 6.1 to 6.3; specs `charge-schedule`,
`boost`, `wall-clock`, design D8), on `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay
`--augment`, the OpenEVSE_Emulator simulator, a vehicle charging) and `sntp_server.py` as the local time server. One
fresh unit per test.

- 6.1: a slot of two minutes, two minutes ahead (waits, starts, stops, then a second slot starts again); a time
  server that never answers, then no server set: a slot that lasts all day starts nothing, a Boost does.
- 6.2: a restart of Nova and a power cut of both, in a slot, outside the slots and during a Boost.
- 6.3: the flash writes over a slot start, a slot end and a Boost, against the same charge in mode Normal.
- m3-schedule-random-start 1.8: a delayed start with a restart of Nova in the middle, MQTT included (skipped without
  NOVA_L2_MQTT=1: a Mosquitto broker on the host, `mqtt_support.py`).
- The worst command of core 1 (`slots_run_worst_us`) with six daily slots in a zone with summer time, recorded in
  `artifacts/schedule/figures.txt`.

The zone is UTC but for the last, so local time is the UTC the responder hands out. The slot edges are the unit's own
(`schedule.in_slot` and `now_minute`), since the emulated clock may run slower than the host's, which only bounds the
waits. A start goes through the 30 s resume dwell, so `$FE` leaves about 30 s after the edge. The 2 s of the spec is
L1 (crates/evse-core). A power cut is that of
`test_session_limit.py`: esp-emu held in reset while the relay reboots the controller.

About 45 min, the slots count in real time. L2 evidence only: an emulated chip, a simulated controller and a Python
time server; nothing here is hardware (L3, tasks 7.x).
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1 and NOVA_L2_SNTP=1 (ci-run.sh sets all four for `nova`),
esp32s3 only. Logs in `artifacts/schedule/`.
"""
import contextlib
import json
import os
import time
from datetime import datetime, timezone
from pathlib import Path

import pytest

from console_support import api, emu_log, sim, stats, stats_reset, try_state, wait_kind
from mqtt_support import BASE, Broker
from mqtt_support import nvs_args as mqtt_nvs_args
from ota_chain import ChainEmu, control_frames, sim_state, wait_confirmed, wait_lock_released
from sntp_server import SntpServer
from test_energy_meter import _first_state_after_boot
from test_flash_churn import stores
from test_http import wait_until
from test_isolation import SLOTS_RUN_BOUND_US
from test_reset import BANNER, CHARGE_WAIT_S, RESTART, chain_unit
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_SNTP") != "1", reason="NOVA_L2_SNTP not set"),
]

PORT = int(os.environ.get("NOVA_L2_SNTP_PORT", "12123"))
GATEWAY = "10.0.2.1"  # esp-emu's gateway: the host's loopback, where the responder listens
SCHEDULE = "/api/v1/schedule"
MODE = "/api/v1/commands/mode"
BOOST = "/api/v1/commands/boost"
STOP_BOOST = "/api/v1/commands/stop-boost"
PAUSE = "/api/v1/commands/pause"
RESUME = "/api/v1/commands/resume"
SYSTEM = "/api/v1/installer/system"
UTC = {"name": "UTC", "offset_min": 0, "summer": None}
# The largest name a zone takes (40 characters), for the largest `PUT`.
PARIS = {"name": "Europe/Paris-padded-to-the-forty-limit-x", "offset_min": 60,
         "summer": {"offset_min": 120, "start": {"month": 3, "week": 5, "weekday": 7, "minute": 120},
                    "end": {"month": 10, "week": 5, "weekday": 7, "minute": 180}}}
SIX_SLOTS = ((60, 120), (300, 360), (540, 600), (780, 840), (1020, 1080), (1260, 1320))
# The edge of a slot to "charging": the 30 s resume dwell, the controller's wake and the next state reading.
START_S = 55
EVERY_DAY = 127
WEEK_MINUTES = 7 * 1440
NO_SCHEDULE = {"enabled": False, "slots": [], "sun_outside": False, "goal_wh": None, "random_start_min": 0,
               "time_zone": None}
# The random start window, and the shortest delay that leaves time for a restart in its middle.
WINDOW_MIN = 6
SHORTEST_DELAY_MIN = 3
IN_SLOT_TOPIC = f"{BASE}/schedule_in_slot"
# The least time between the end of a delay and `$FE`: the 30 s resume dwell, less the step of the host's polls.
LEAST_DWELL_S = 28
CONNECTED = 2  # the simulator's state with a vehicle that does not ask for charge
STORED = "config: UserStored"
# How long a unit is watched to send nothing: past the 30 s minimum off time, so a resume would have been sent.
QUIET_S = 45


def _artifacts(name: str) -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "schedule" / name


@contextlib.contextmanager
def _unit(name: str, behaviour: str = "good", nvs: tuple[str, ...] = ()):
    """A charging unit with the responder stored as its time server. Yields the unit and the responder."""
    with SntpServer(PORT, [behaviour]) as server, \
            chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts(name), emu_timeout="1800s",
                       nvs_args=("--sntp-server", GATEWAY, *nvs)) as unit:
        wait_confirmed(ChainEmu(unit))  # a reset before the image mark would roll back; energy writes wait for it
        wait_lock_released(ChainEmu(unit), 90)
        wait_kind(unit, "charging", CHARGE_WAIT_S, "the first charge")
        yield unit, server


def _state(unit) -> dict:
    s = try_state(unit)
    assert s is not None, "the unit did not answer GET state"
    return s


def _command(unit, path: str, body: dict) -> None:
    status, doc = api(unit, "POST", path, body)
    assert status == 200, (path, status, doc)


def _wait_stored(unit, offset: int) -> None:
    wait_until(lambda: STORED in emu_log(unit)[offset:], timeout_s=45, what="the user record stored", step_s=0.5)


def _put(unit, slots, zone: dict = UTC, goal_wh: int | None = None, random_start_min: int = 0) -> None:
    """The schedule on, with `slots` (start and end as minutes of the local day) every day."""
    body = {"enabled": True, "sun_outside": False, "goal_wh": goal_wh, "random_start_min": random_start_min,
            "time_zone": zone,
            "slots": [{"days": EVERY_DAY, "start_minute": s, "end_minute": e} for s, e in slots]}
    status, doc = api(unit, "PUT", SCHEDULE, body)
    assert (status, doc) == (200, body), (status, doc)


def _put_schedule(unit, *slots: tuple[int, int]) -> None:
    """A new schedule in UTC; waits for its store."""
    offset = len(emu_log(unit))
    _put(unit, slots)
    _wait_stored(unit, offset)


def _set_mode(unit, mode: str) -> None:
    offset = len(emu_log(unit))
    _command(unit, MODE, {"mode": mode})
    _wait_stored(unit, offset)


def _minutes_ahead(minutes: int) -> int:
    """The Unix time of a whole minute, `minutes` to `minutes + 1` from now."""
    return (int(time.time()) // 60 + minutes + 1) * 60


def _slot(start_s: int, length_min: int = 2) -> tuple[int, int]:
    start = start_s // 60 % 1440
    return start, (start + length_min) % 1440


def _week_minute(unix_s: float) -> int:
    at = datetime.fromtimestamp(unix_s, timezone.utc)
    return at.weekday() * 1440 + at.hour * 60 + at.minute


def _frames(unit, offset: int) -> list[str]:
    """The `$FS`, `$FE` and `$SB` Nova wrote since `offset` of its console."""
    return [body for _, body in control_frames(emu_log(unit)[offset:])]


def _waiting(unit, timeout_s: float = 60) -> dict:
    """Paused by Nova for the schedule and nothing else."""
    def ready():
        s = try_state(unit)
        return s if s and s["link"] == "up" and s["status"]["kind"] == "paused" \
            and s["status"]["paused_by"] == "gate" and s["closed_gates"] == ["schedule"] else None

    return wait_until(ready, timeout_s=timeout_s, what="paused, waiting for the schedule", step_s=0.5)


def _stays_waiting(unit, offset: int, seconds: float = QUIET_S) -> None:
    """For `seconds`: the gate closed, and no `$FE` since `offset`."""
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        s = _state(unit)
        assert "schedule" in s["closed_gates"] and s["status"]["kind"] == "paused", (s["status"], s["closed_gates"])
        time.sleep(1)
    assert "FE" not in _frames(unit, offset), _frames(unit, offset)


def _restart(unit) -> int:
    """Nova alone (the controller goes on as it is). Returns the console offset of the new boot."""
    banners, offset = emu_log(unit).count(BANNER), len(emu_log(unit))
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    _first_state_after_boot(unit, banners)
    return offset + emu_log(unit)[offset:].rfind(BANNER)


def _power_cut(unit) -> int:
    """Both lose power (module docstring); the vehicle asks for charge again once Nova has released the boot lock.
    Returns the console offset of the new boot."""
    banners = emu_log(unit).count(BANNER)
    assert _control(unit["emu_ctl"], "en low") == "ok", "esp-emu refused `en low`"
    assert _control(unit["relay_ctl"], "reboot lock no-ab") == "ok"
    sim(unit, "/api/ev/stop_charge")
    sim(unit, "/api/evse/enable")
    wait_until(lambda: sim_state(ChainEmu(unit)) == CONNECTED, timeout_s=30, what="the controller awake, not charging",
               step_s=0.5)
    offset = len(emu_log(unit))
    assert _control(unit["emu_ctl"], "en high") == "ok", "esp-emu refused `en high`"
    _first_state_after_boot(unit, banners)
    wait_lock_released(ChainEmu(unit), 150)
    sim(unit, "/api/ev/request_charge")
    return offset


def _wait_state(unit, check, timeout_s: float, what: str) -> dict:
    def ready():
        s = try_state(unit)
        return s if s and s["link"] == "up" and check(s) else None

    return wait_until(ready, timeout_s=timeout_s, what=what, step_s=0.5)


def _clock_known(unit) -> dict:
    """The time server has answered; with or without a schedule."""
    return _wait_state(unit, lambda s: s["clock"]["state"] == "synced", 90, "the time known")


def _slots_read(unit) -> dict:
    """With the schedule on: core 1 has the time and says whether this is a slot."""
    return _wait_state(unit, lambda s: s["schedule"]["in_slot"] is not None, 90, "the slots read")


def _edge(unit, in_slot: bool, at_s: int) -> dict:
    """The unit's own edge of the slot at `at_s`: the first state with `in_slot`, at that minute of the unit's clock."""
    s = _wait_state(unit, lambda s: s["schedule"]["in_slot"] is in_slot, at_s - time.time() + 90,
                    f"in_slot {in_slot}")
    assert (s["schedule"]["now_minute"] - _week_minute(at_s)) % WEEK_MINUTES == 0, s["schedule"]
    return s


def _boost(unit) -> None:
    _command(unit, BOOST, {"duration_s": 900})
    state = wait_kind(unit, "charging", CHARGE_WAIT_S, "the boosted charge")
    assert state["boost"] and 0 < state["boost"]["left_s"] <= 900, state["boost"]
    assert "schedule" not in state["closed_gates"], state["closed_gates"]


# ---- 6.1 ---------------------------------------------------------------------------------------------------------

def test_scenario_slot_waits_starts_stops_and_starts_again():
    """Spec "Plugged in the evening" and "End of the slot": a slot of two minutes, two minutes ahead, and another two
    minutes after it. Before each, no `$FE`; in each, the charge; at each end, `$FS`."""
    with _unit("slots") as (unit, server):
        _clock_known(unit)
        first = _minutes_ahead(2)
        second = first + 240
        _put_schedule(unit, _slot(first), _slot(second))
        offset = len(emu_log(unit))
        _set_mode(unit, "scheduled")
        _waiting(unit)
        schedule = _slots_read(unit)["schedule"]
        assert schedule["enabled"] and schedule["in_slot"] is False, schedule
        assert abs(schedule["now_minute"] - _week_minute(time.time())) <= 1, schedule
        assert schedule["next_minute"] % WEEK_MINUTES == _week_minute(first), schedule
        for start in (first, second):
            until = time.monotonic() + start - time.time() + 90
            while True:
                # The frames first: a `$FE` in them with the slot still not begun then is one sent too early.
                frames = _frames(unit, offset)
                if _state(unit)["schedule"]["in_slot"]:
                    break
                assert "FE" not in frames, frames
                assert time.monotonic() < until, "the slot never began"
                time.sleep(1)
            _edge(unit, True, start)
            wait_kind(unit, "charging", START_S, "the charge of the slot")
            assert "FE" in _frames(unit, offset), _frames(unit, offset)

            offset = len(emu_log(unit))
            _edge(unit, False, start + 120)
            _waiting(unit, 30)
            assert "FS" in _frames(unit, offset) and "FE" not in _frames(unit, offset), _frames(unit, offset)
        assert server.snapshot(), "the time never came from the local server"


def test_scenario_no_answer_then_no_server_waits_then_boost():
    """Spec "Power cut at night without Internet" and "No clock": the time server never answers, then none is set. The
    slot lasts 24 h, so only the unknown time keeps the car waiting; a Boost charges it."""
    with _unit("no-time", "silent") as (unit, server):
        _put_schedule(unit, (0, 0))
        offset = len(emu_log(unit))
        _set_mode(unit, "scheduled")
        schedule = _waiting(unit)["schedule"]
        assert (schedule["in_slot"], schedule["now_minute"], schedule["next_minute"]) == (None, None, None), schedule
        _stays_waiting(unit, offset)
        assert server.snapshot(), "no query reached the silent server"

        status, system = api(unit, "GET", SYSTEM, session=True)
        assert status == 200, (status, system)
        system = {"hostname": system["hostname"], "sntp_server": ""}
        status, doc = api(unit, "PUT", SYSTEM, system, session=True)
        assert (status, doc) == (200, {"restart_required": True}), (status, doc)
        offset = _restart(unit)
        assert _waiting(unit)["schedule"]["in_slot"] is None
        assert "sntp: disabled, no server stored" in emu_log(unit)[offset:]
        _stays_waiting(unit, offset)

        _boost(unit)
        assert _state(unit)["schedule"]["in_slot"] is None
        _command(unit, STOP_BOOST, {})
        assert _waiting(unit)["boost"] is None


# ---- random start (m3-schedule-random-start 1.8) -----------------------------------------------------------------

def _delayed_start(unit) -> tuple[int, int]:
    """Tries starts until one is delayed by SHORTEST_DELAY_MIN or more: the delay of a start follows from the unit's
    identifier and cannot be chosen. Returns the planned start and the delayed one, Unix times of whole minutes."""
    base, delays = _minutes_ahead(2), []
    for attempt in range(12):
        # Off between two tries, so that the state never shows the answer of the try before.
        assert api(unit, "PUT", SCHEDULE, NO_SCHEDULE) == (200, NO_SCHEDULE)
        _wait_state(unit, lambda s: s["schedule"]["next_minute"] is None, 30, "no schedule")
        start = base + 60 * attempt
        _put(unit, [_slot(start, 20)], random_start_min=WINDOW_MIN)
        schedule = _wait_state(unit, lambda s: s["schedule"]["next_minute"] is not None, 30, "the next change")["schedule"]
        delay = (schedule["next_minute"] - _week_minute(start)) % WEEK_MINUTES
        assert schedule["in_slot"] is False and delay <= WINDOW_MIN, (schedule, _week_minute(start))
        delays.append(delay)
        if delay >= SHORTEST_DELAY_MIN:
            print(f"delays of the starts tried, min: {delays}")
            return start, start + 60 * delay
    raise AssertionError(f"no start delayed by {SHORTEST_DELAY_MIN} min or more: {delays}")


def _delayed(schedule: dict) -> tuple[bool | None, int]:
    """`in_slot`, and the next change as a minute of the week (the state counts past the week's end)."""
    return schedule["in_slot"], schedule["next_minute"] % WEEK_MINUTES


def _values(sub, mark: int) -> list[str]:
    return [m.payload for m in sub.since(mark, IN_SLOT_TOPIC)]


def _firmware_figures(unit, what: str) -> None:
    read = stats(unit)
    stack, heap = read["stack"], read["heap"]
    figures = {"random_start": what, "main_stack_free": stack["main_total"] - stack["main_used"], "stack": stack,
               "heap_free": heap["free"], "heap_lowest": heap["min_free"]}
    print(figures)
    with _artifacts("figures.txt").open("a") as f:
        f.write(json.dumps(figures) + "\n")


@pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set")
def test_scenario_delayed_start_with_a_restart():
    """Spec "Restart during the delay", "During the delay" and "Random delay of a start": a slot whose start is delayed
    by 3 min or more, and a restart of Nova during the delay. The next change is the same before and after it, `$FE`
    leaves at the end of the delay and not before, and MQTT gives `schedule_in_slot` `OFF` until then."""
    with Broker() as home, home.subscribe(f"{BASE}/#") as sub:
        with _unit("random-start", nvs=tuple(mqtt_nvs_args(home)[0])) as (unit, _):
            _clock_known(unit)
            planned, delayed = _delayed_start(unit)
            planned_min, delayed_min = _week_minute(planned), _week_minute(delayed)
            mark = sub.mark()
            offset = len(emu_log(unit))
            _set_mode(unit, "scheduled")
            assert _delayed(_waiting(unit)["schedule"]) == (False, delayed_min)
            sub.wait(IN_SLOT_TOPIC, "OFF", timeout_s=60)

            # The restart, once the planned start has passed.
            schedule = _wait_state(unit, lambda s: (s["schedule"]["now_minute"] - planned_min) % WEEK_MINUTES < 5,
                                   planned - time.time() + 90, "the planned start")["schedule"]
            assert _delayed(schedule) == (False, delayed_min), schedule
            assert "FE" not in _frames(unit, offset), _frames(unit, offset)
            _firmware_figures(unit, "before the restart")
            restarted = sub.mark()
            offset = _restart(unit)
            _slots_read(unit)
            schedule = _waiting(unit)["schedule"]
            assert _delayed(schedule) == (False, delayed_min), schedule
            assert (schedule["now_minute"] - planned_min) % WEEK_MINUTES < (delayed - planned) // 60, schedule
            sub.wait(IN_SLOT_TOPIC, "OFF", mark=restarted, timeout_s=60)

            until = time.monotonic() + delayed - time.time() + 90
            while True:
                # The frames and the topic first: with the delay still running after them, neither was too early.
                frames, published = _frames(unit, offset), _values(sub, mark)
                schedule = _state(unit)["schedule"]
                if schedule["in_slot"]:
                    break
                assert _delayed(schedule) == (False, delayed_min), schedule
                assert "FE" not in frames and set(published) == {"OFF"}, (frames, published)
                assert time.monotonic() < until, "the delay never ended"
                time.sleep(1)
            ended = time.monotonic()
            assert schedule["now_minute"] == delayed_min, (schedule, delayed_min)
            wait_until(lambda: "FE" in _frames(unit, offset), timeout_s=START_S, what="`$FE`", step_s=0.5)
            dwell_s = time.monotonic() - ended
            assert dwell_s >= LEAST_DWELL_S, f"`$FE` {dwell_s:.1f} s after the end of the delay"
            wait_kind(unit, "charging", START_S, "the delayed charge")
            sub.wait(IN_SLOT_TOPIC, "ON", mark=restarted, timeout_s=30)
            print(f"delay {(delayed - planned) // 60} min, `$FE` {dwell_s:.1f} s after its end")
            _firmware_figures(unit, "after the delayed start")


# ---- 6.2 ---------------------------------------------------------------------------------------------------------

def test_scenario_restart_and_power_cut_in_a_slot():
    """Spec "Nova is in a slot or not at every instant": after either, the charge of the slot goes on or comes back by
    itself once the time is known."""
    with _unit("in-slot") as (unit, _):
        _clock_known(unit)
        _put_schedule(unit, (0, 0))
        _set_mode(unit, "scheduled")
        assert _state(unit)["status"]["kind"] == "charging"
        for reboot in (_restart, _power_cut):
            reboot(unit)
            _slots_read(unit)
            state = wait_kind(unit, "charging", CHARGE_WAIT_S, f"the charge after {reboot.__name__}")
            assert state["mode"] == "scheduled" and state["schedule"]["in_slot"] is True, state["schedule"]


def test_scenario_restart_and_power_cut_outside_the_slots():
    """Outside the slots, neither sends a `$FE`: before the time is known, and after."""
    with _unit("outside") as (unit, _):
        _clock_known(unit)
        _put_schedule(unit, _slot(_minutes_ahead(120), 60))
        _set_mode(unit, "scheduled")
        _waiting(unit)
        for reboot in (_restart, _power_cut):
            offset = reboot(unit)
            _slots_read(unit)
            state = _waiting(unit)
            assert state["mode"] == "scheduled" and state["schedule"]["in_slot"] is False, state["schedule"]
            _stays_waiting(unit, offset)


def test_scenario_restart_and_power_cut_during_a_boost():
    """Spec "What ends a Boost" ("any restart of Nova") and "Power cut": the Boost is gone and the car waits."""
    with _unit("boost") as (unit, _):
        _clock_known(unit)
        _put_schedule(unit, _slot(_minutes_ahead(120), 60))
        _set_mode(unit, "scheduled")
        _waiting(unit)
        for reboot in (_restart, _power_cut):
            _boost(unit)
            offset = reboot(unit)
            _slots_read(unit)
            state = _waiting(unit)
            assert state["boost"] is None and state["mode"] == "scheduled", (state["boost"], state["mode"])
            _stays_waiting(unit, offset)


# ---- 6.3 ---------------------------------------------------------------------------------------------------------

def _energy_stored(unit, offset: int) -> None:
    wait_until(lambda: "config: store Energy ok=true" in emu_log(unit)[offset:], timeout_s=90,
               what="the energy meter stored", step_s=0.5)
    time.sleep(5)  # a second store behind it would show


def _unplug(unit) -> None:
    """While charging (a sleeping simulator reads no unplug); waits for the store of the session's close."""
    offset = len(emu_log(unit))
    sim(unit, "/api/ev/disconnect")
    _energy_stored(unit, offset)


def _plug(unit) -> None:
    for path in ("/api/ev/connect", "/api/ev/request_charge"):
        sim(unit, path)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge")


def _energy_stores(text: str) -> int:
    return sum(1 for s in stores(text) if s["key"] == "Energy")


def test_scenario_flash_writes_over_a_slot_and_a_boost():
    """Spec "A week of slots" and "Same charge with and without a Boost". Two charges of the same shape, each from a
    plug-in to an unplug and shorter than the 300 s between periodic saves, so the meter is stored once, at the close:
    one with a slot start, a slot end and a Boost, without a write of the user record; one in mode Normal."""
    with _unit("writes") as (unit, _):
        _clock_known(unit)
        start = _minutes_ahead(3)
        _put_schedule(unit, _slot(start))
        while time.time() < start - 75:
            time.sleep(1)
        _unplug(unit)
        saved = time.monotonic()  # the periodic save is due 300 s after this one
        _plug(unit)
        changed = len(emu_log(unit))
        _set_mode(unit, "scheduled")
        # The positive control of the line looked for below.
        assert "config: store User" in emu_log(unit)[changed:]
        _waiting(unit)

        offset = len(emu_log(unit))
        _edge(unit, True, start)
        wait_kind(unit, "charging", START_S, "the charge of the slot")
        _edge(unit, False, start + 120)
        _waiting(unit, 30)
        _boost(unit)
        time.sleep(20)
        _unplug(unit)
        scheduled = emu_log(unit)[offset:]
        assert time.monotonic() - saved < 295, "too long for a single meter store"
        assert _state(unit)["boost"] is None

        _set_mode(unit, "normal")
        offset = len(emu_log(unit))
        _plug(unit)
        time.sleep(90)
        _command(unit, PAUSE, {})
        wait_kind(unit, "paused", 30, "the pause")
        time.sleep(30)
        _command(unit, RESUME, {})
        wait_kind(unit, "charging", CHARGE_WAIT_S, "the resumed charge")
        time.sleep(20)
        _unplug(unit)
        normal = emu_log(unit)[offset:]

    assert "config: store User" not in scheduled, scheduled[-3000:]
    assert (_energy_stores(scheduled), _energy_stores(normal)) == (1, 1), (stores(scheduled), stores(normal))


# ---- the cost of the slots ---------------------------------------------------------------------------------------

def test_scenario_command_time_with_six_slots_and_summer_time():
    """Design D8: the walk over the edges of six daily slots, with the clock changes of a zone with summer time, stays
    outside the critical section of the command path. Each command follows a changed schedule. A `PUT` that core 1
    takes between two steps of one turn cannot be timed from the host, so the figure is the worst of 20 tries."""
    with _unit("cost") as (unit, _):
        _clock_known(unit)
        _put(unit, SIX_SLOTS, PARIS)
        _set_mode(unit, "scheduled")
        _slots_read(unit)
        stats_reset(unit)
        for i in range(20):
            _put(unit, SIX_SLOTS, PARIS, goal_wh=50_000 + i)
            _command(unit, MODE, {"mode": "scheduled"})
        read = stats(unit)
    worst = read["control"]["slots_run_worst_us"]
    # The high-water marks since the boot, after `PUT`s of the largest schedule.
    figures = {"slots_run_worst_us": worst, "stack": read["stack"]}
    print(figures)
    with _artifacts("figures.txt").open("a") as f:
        f.write(json.dumps(figures) + "\n")
    assert 0 < worst < SLOTS_RUN_BOUND_US, figures
