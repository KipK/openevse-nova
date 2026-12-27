"""L2: Nova's own energy meter on the full chain (change m2-phases-energy-meter, group 6; specs `energy-meter`, `local-api`
"Installer energy meter", `config-storage`/`firmware-runtime` restart rules), on `test_reset.chain_unit` (esp-emu with
the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator, a vehicle charging at 16 A).

- 6.1 `test_scenario_three_phase_power_and_energy_rate`: a three-phase unit shows `power_w` = 3 x V x I and its session
  energy rises at that power (the single-phase figures are the ones `test_scenarios.py` and `test_web_ui_api.py` read).
- 6.2 `test_scenario_nova_restart_during_a_charge`: an installer restart saves the meter first (the console line
  `restart: energy flush Asked`), the session continues from that save; a reset of the chip (no flush, as a power cut)
  continues from the last save, without the energy counted after it.
- 6.3 `test_scenario_controller_reboot_keeps_the_session` (probe A12 on the simulator): `$FR` through the console and the
  relay's simulated reboot (`$AT 00 00 16 4000`, `$AB`) with the vehicle plugged and not charging; the session stays
  open, never goes back; the `$GS`, `$AT` and status events seen are printed.
- 6.4 `test_scenario_energy_import_and_reset`: import (`$GU` x phases + the open session), a second import is 409, a reset
  allows it again, a changed total is 409, a second read while one is pending is `busy`, a cut link is `link_not_ready`.
- 6.5 `test_off_behind_a_collecting_energy_store`: an Off behind an energy store that collects garbage, on a map that
  holds all six keys (`nova-nvs --aged-for-energy`), stored within the 1000 ms bound; the figure is recorded.

L2 evidence only: esp-emu keeps its own clock (figures are guest time), the simulator is not the controller (it never
reports state 0x00 itself; the relay's `--augment` injects the boot `$AT`), and nothing here is hardware (L3 8.1-8.3).
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1 (ci-run.sh sets all three for `nova`), esp32s3 only.
Logs in `artifacts/energy-meter/`, figures in `artifacts/energy-meter/figures.txt`.
"""
import json
import os
import re
import threading
import time
from pathlib import Path

import pytest

from console_support import api, command, emu_log, relay_len, relay_text, sim, stats, toggle, try_state, wait_kind
from test_flash_churn import OFF_STORED_BOUND_MS, USER_STORED, off_latencies, stored_after, stores
from test_http import wait_until
from test_reset import BANNER, CHARGE_WAIT_S, REBOOT_WAIT_S, RESTART, chain_unit
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

LIMITS = "/api/v1/installer/limits"
ENERGY = "/api/v1/installer/energy"
IMPORT = "/api/v1/installer/energy/import"
RESET = "/api/v1/installer/energy/reset"
NOMINAL_MV = 230_000  # `config::DEFAULT_NOMINAL_VOLTAGE_MV`, the system record of the L2 fixture keeps it
FLUSH = re.compile(r"restart: energy flush (\w+) \(waited for it (true|false)\)")
SETTLED = "restart: configuration settled"


def _image() -> Path:
    return Path(os.environ.get("NOVA_L2_IMAGE", ""))


def _artifacts(name: str) -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "energy-meter" / name


def _figures(name: str, figures: dict) -> None:
    line = f"6.x {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    root = _artifacts("")
    root.mkdir(parents=True, exist_ok=True)
    with (root / "figures.txt").open("a") as f:
        f.write(line + "\n")


def _state(unit) -> dict:
    s = try_state(unit)
    assert s is not None, "the unit did not answer GET state"
    return s


def _energy(unit) -> dict:
    return _state(unit)["energy"]


def _uptime_ms(unit) -> int:
    return stats(unit)["uptime_ms"]


def _charging(unit) -> dict:
    return wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")


def _wait_session_wh(unit, wh: int, timeout_s: float = 120) -> dict:
    return wait_until(lambda: (e := _energy(unit))["session_open"] and e["session_wh"] >= wh and e,
                      timeout_s=timeout_s, what=f"a session of {wh} Wh", step_s=1.0)


def _vehicle_stops_asking(unit) -> None:
    """The simulated vehicle stops asking for charge: state B, vehicle connected, relay open. (A pause is not used where
    the console must send `$FR`: the simulator keeps reporting the relay-closed flag 0x0040 in the sleeping state, and
    the console refuses `$FR` while that flag shows. A real controller clears it; L3 task 8.3.)"""
    sim(unit, "/api/ev/stop_charge")
    wait_kind(unit, "connected", 60, "the vehicle connected, not charging")


def _first_state_after_boot(unit, banners: int, log_from: int = 0) -> dict:
    """The first state the restarted unit answers: its energy is what the boot restored, with at most a few seconds of
    counting added once the link is up again."""
    wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=REBOOT_WAIT_S, what="the chip to restart",
               step_s=0.5)
    return wait_until(lambda: try_state(unit), timeout_s=REBOOT_WAIT_S, what="the unit to answer again", step_s=0.2)


# ---- 6.1 ---------------------------------------------------------------------------------------------------------

@pytest.fixture(scope="module")
def three_phase():
    """One three-phase unit (an installer record with `phases` 3) shared by 6.1 and 6.4."""
    with chain_unit(_image(), _artifacts("three-phase"), emu_timeout="2400s", phases=3) as unit:
        _charging(unit)
        yield unit


def test_scenario_three_phase_power_and_energy_rate(three_phase):
    """Spec `energy-meter` "Three-phase charge" and "Energy is integrated only from fresh charging readings": with the
    phase count 3 at the nominal 230000 mV, `measurements.power_w` is 3 x V x I of the same state (within 1 %), and the
    session energy rises at that power: its rise over 40 guest seconds (the uptime of `/debug/stats` at both ends) is
    within 10 % of power x time. The installer resource reports the stored count (3, not defaulted), and the total
    rises with the session."""
    unit = three_phase
    status, doc = api(unit, "GET", LIMITS, session=True)
    assert (status, doc["phases"], doc["phases_defaulted"]) == (200, 3, False), (status, doc)
    session = _wait_session_wh(unit, 5)
    del session

    samples = []
    for _ in range(5):
        t0 = _uptime_ms(unit)
        state = _state(unit)
        t1 = _uptime_ms(unit)
        samples.append(((t0 + t1) / 2000, state))
        time.sleep(8)
    for _, state in samples:
        m = state["measurements"]
        assert m["power_w"] and not m["power_w"]["stale"], m
        expected = 3 * NOMINAL_MV / 1000 * m["current_ma"]["value"] / 1000
        assert abs(m["power_w"]["value"] - expected) <= max(15, expected * 0.01), (m["power_w"], expected, m["current_ma"])
        assert state["energy"]["session_open"] is True and state["energy"]["total_wh"] >= state["energy"]["session_wh"]
    # The total runs with the session: what it holds above it was counted before the session opened (the simulator
    # charges at once while the relay still reports the boot lock, whose readings carry no presence, design A12/D3).
    gaps = [s["energy"]["total_wh"] - s["energy"]["session_wh"] for _, s in samples]
    assert max(gaps) - min(gaps) <= 2, f"the total did not follow the session: {gaps}"
    (t_a, first), (t_b, last) = samples[0], samples[-1]
    seconds = t_b - t_a
    mean_w = sum(s["measurements"]["power_w"]["value"] for _, s in samples) / len(samples)
    rise = last["energy"]["session_wh"] - first["energy"]["session_wh"]
    wanted = mean_w * seconds / 3600
    _figures("three-phase", {"guest_s": round(seconds, 1), "mean_power_w": round(mean_w), "rise_wh": rise,
                             "wanted_wh": round(wanted, 1), "rate_wh_per_s": round(rise / seconds, 3)})
    assert abs(rise - wanted) <= max(3, wanted * 0.10), (rise, wanted, seconds)
    assert mean_w > 10_000, f"a three-phase 16 A charge is about 11 kW, the power read {mean_w} W"


# ---- 6.2 ---------------------------------------------------------------------------------------------------------

def test_scenario_nova_restart_during_a_charge():
    """Spec `energy-meter` "Nova restarts during a charge" and "Installer restart during a charge". A charge runs for
    about 40 s (about 40 Wh single-phase, no save yet in this unit: the periodic save is 300 s apart). An installer
    restart then logs `restart: energy flush Asked (waited for it true)` before `configuration settled`, and the new
    boot restores that save: its first state shows the session open at the energy of the moment of the restart (at
    most a few seconds of counting more), then the session keeps rising, never restarting from 0. A second restart of
    the chip with `--control-tcp reset` (no flush, as a power cut) restores the save of the first restart: the
    energy counted since is lost and the session still continues."""
    with chain_unit(_image(), _artifacts("restart"), emu_timeout="1500s") as unit:
        _charging(unit)
        before = _wait_session_wh(unit, 30)["session_wh"]
        banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
        status, doc = api(unit, "POST", RESTART, {}, session=True)
        assert (status, doc) == (202, {}), (status, doc)
        first = _first_state_after_boot(unit, banners)
        console = emu_log(unit)[start:]
        old = console[:console.find(BANNER)]
        flush = FLUSH.search(old)
        assert flush, "no `restart: energy flush` line before the restart:\n" + old[-1500:]
        assert (flush.group(1), flush.group(2)) == ("Asked", "true"), flush.group(0)
        assert old.index(flush.group(0)) < old.index(SETTLED), "the flush line comes after `settled`"
        saved = first["energy"]
        print(f"energy before the restart {before} Wh; first state of the new boot: {saved}")
        assert saved["session_open"] is True and saved["total_wh"] >= saved["session_wh"], saved
        assert before <= saved["session_wh"] <= before + 25, (before, saved)

        # The restored session continues (the vehicle is still plugged) and never goes back to 0.
        seen = []
        _charging(unit)
        wait_until(lambda: seen.append(_energy(unit)) or seen[-1]["session_wh"] >= saved["session_wh"] + 30,
                   timeout_s=150, what="the session 30 Wh above its restored value", step_s=1.0)
        assert all(e["session_open"] and e["session_wh"] >= saved["session_wh"] for e in seen), seen
        assert [e["session_wh"] for e in seen] == sorted(e["session_wh"] for e in seen), seen
        grown = seen[-1]["session_wh"]

        # A chip reset: no flush, so the save of the first restart is what comes back (the energy since is lost).
        banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
        assert _control(unit["emu_ctl"], "reset") == "ok"
        second = _first_state_after_boot(unit, banners)
        assert FLUSH.search(emu_log(unit)[start:emu_log(unit).rfind(BANNER)]) is None, "a chip reset flushed"
        restored = second["energy"]
        _figures("restart", {"before_restart_wh": before, "restored_wh": saved["session_wh"], "grown_wh": grown,
                             "restored_after_reset_wh": restored["session_wh"]})
        assert restored["session_open"] is True, restored
        # Not against `saved`: it was read some seconds after its own boot, so it can hold more than the save does.
        assert before <= restored["session_wh"] <= before + 25, (before, saved, restored)
        assert restored["session_wh"] < grown - 15, f"the energy since the last save came back: {restored} vs {grown}"
        _charging(unit)
        after = wait_until(lambda: (e := _energy(unit))["session_wh"] > restored["session_wh"] + 5 and e,
                           timeout_s=120, what="the session rising again", step_s=1.0)
        assert after["session_open"], after


# ---- 6.3 ---------------------------------------------------------------------------------------------------------

_RAPI = re.compile(r"^\s*(\d+) INFO +rapi: \d+ (TX|RX) (\$\S.*)$", re.M)
_EVENT = re.compile(r"^\s*(\d+) INFO +\S+: charger: event \d+ ((?:Status|Link)\(.*)$", re.M)


def _states_seen(console: str) -> list[str]:
    """What the link read after the controller's reboot, in order: every `Status`/`Link` event, and the replies to
    `$GS` and the asynchronous `$AT`/`$AB` lines (the console's own raw frames)."""
    out = []
    asked_gs = False
    entries = sorted([(int(m.group(1)), "event " + m.group(2)) for m in _EVENT.finditer(console)]
                     + [(int(m.group(1)), f"{m.group(2)} {m.group(3)}") for m in _RAPI.finditer(console)])
    for ms, text in entries:
        if text.startswith("TX $GS"):
            asked_gs = True
        elif text.startswith("RX $OK") and asked_gs:
            out.append(f"{ms} $GS reply {text[3:]}")
            asked_gs = False
        elif text.startswith(("RX $AT", "RX $AB")) or text.startswith("event "):
            out.append(f"{ms} {text}")
    return out


def test_scenario_controller_reboot_keeps_the_session():
    """Spec `energy-meter` "Controller reboot with the vehicle plugged" and design A12, task 6.3 (probe A12 on the
    simulator). A charge runs, then the vehicle stops asking for charge (the console refuses `$FR` while the relay shows closed), the console `$FR` is sent and
    the relay's `--augment` plays the controller's reboot: `$AT 00 00 16 4000` (state 0x00, boot lock) and `$AB`. A
    sampler reads the state every 200 ms from before the `$FR` until the link is up again and the status settled: the
    session never closes, its energy never goes back, and after the vehicle asks again the charge adds to it. The simulator does
    not reboot (its `$FR` is `$OK` and nothing else), so the states seen are the relay's boot reading and the
    simulator's own `$GS` with the boot-lock flag: printed below. The real controller's states are L3 task 8.3."""
    with chain_unit(_image(), _artifacts("controller-reboot"), emu_timeout="1500s") as unit:
        _charging(unit)
        before = _wait_session_wh(unit, 20)
        _vehicle_stops_asking(unit)
        e0 = _energy(unit)
        assert e0["session_open"] and e0["session_wh"] >= before["session_wh"], (before, e0)
        toggle(unit, True)
        samples, halt = [], threading.Event()

        def sampler() -> None:
            while not halt.is_set():
                s = try_state(unit)
                if s:
                    samples.append((time.monotonic(), s["link"], s["status"]["kind"], s["vehicle_connected"],
                                    s["energy"]["session_open"], s["energy"]["session_wh"], s["energy"]["total_wh"]))
                time.sleep(0.2)

        thread = threading.Thread(target=sampler, daemon=True)
        thread.start()
        start = len(emu_log(unit))
        try:
            status, doc = command(unit, "$FR", timeout=30)
            assert (status, doc["outcome"]) == (200, "ok"), (status, doc)
            # The link resyncs after the `$AB` and the boot lock is released (`$SB`): wait for it and for a status.
            wait_until(lambda: "RX $AB 00" in emu_log(unit)[start:], timeout_s=30, what="the `$AB`", step_s=0.5)
            wait_until(lambda: samples and samples[-1][1] == "up" and samples[-1][2] == "connected"
                       and "TX $SB" in emu_log(unit)[start:], timeout_s=90, what="the resync after the reboot",
                       step_s=0.5)
            time.sleep(3)
        finally:
            halt.set()
            thread.join(timeout=5)
        console = emu_log(unit)[start:]
        seen = _states_seen(console)
        kinds = sorted({(link, kind, vehicle) for _, link, kind, vehicle, *_ in samples})
        print("A12 on the simulator, in order (guest ms, what the link read):")
        for line in seen:
            print("   ", line)
        print("states of the API across the reboot (link, status, vehicle_connected):", kinds)
        _figures("controller-reboot", {"api_states": [list(k) for k in kinds], "link_events": seen[:40],
                                       "samples": len(samples)})
        assert samples, "no state sampled"
        assert all(s[4] for s in samples), f"the session closed across the controller's reboot: {samples}"
        wh = [s[5] for s in samples]
        assert wh == sorted(wh) and wh[0] >= e0["session_wh"], f"the session energy went back: {wh}"
        assert [s[6] for s in samples] == sorted(s[6] for s in samples), "the total went back"
        assert any(line for line in seen if "$AT 00 00 16 4000" in line or "RX $AT 00" in line), seen[:10]

        # The vehicle is still plugged and asks for charge again: the same session goes on.
        sim(unit, "/api/ev/request_charge")
        _charging(unit)
        later = wait_until(lambda: (e := _energy(unit))["session_wh"] > wh[-1] + 5 and e, timeout_s=120,
                           what="the session rising after the charge resumes", step_s=1.0)
        assert later["session_open"] and later["session_wh"] >= wh[-1], later


# ---- 6.4 ---------------------------------------------------------------------------------------------------------

def _read(unit) -> dict:
    status, doc = api(unit, "GET", ENERGY, session=True, timeout=30)
    assert status == 200, (status, doc)
    return doc


def _code(doc: dict) -> str:
    return doc["error"]["code"]


def _gu_frames(unit, offset: int) -> int:
    return relay_text(unit, offset).count(" $GU")


def _read_while_another_is_pending(unit, controller: int) -> dict:
    """A read with every answer of the controller delayed; a second read and an import find it `busy`. Returns its answer.
    The delay stays under the second between two `$GG`: above it a `$GG` is always due, and `$GU` goes after every poll."""
    assert _control(unit["relay_ctl"], "delay 900") == "ok"
    try:
        pending = {}
        reader = threading.Thread(target=lambda: pending.update(_read(unit)))
        reader.start()
        time.sleep(0.2)
        second = _read(unit)
        assert second["controller_total_wh"] is None and second["import_wh"] is None, second
        status, doc = api(unit, "POST", IMPORT, {"controller_total_wh": controller}, session=True, timeout=30)
        assert (status, _code(doc)) == (503, "busy"), (status, doc)
        reader.join(timeout=30)
        return pending
    finally:
        assert _control(unit["relay_ctl"], "delay 0") == "ok"


def test_scenario_energy_import_and_reset(three_phase):
    """Spec `energy-meter` "One import of the controller total", "An import is refused unless its inputs hold",
    "Installer meter reset" and `local-api` "Installer energy meter", with the relay's `--augment` answering `$GU` as the
    controller does (`$OK <Ws> <total Wh>`; the simulator's session Wh stands in for the lifetime total). The charge is
    stopped first (the vehicle stops asking) so that the simulator's total stands still. Then: a read; an import sets `$GU` x 3 + the open session
    and the state shows it; a second import is 409 `import_not_allowed`; a reset zeros the total and the session
    (the session stays open) and allows an import again; an import confirming another total is 409
    `controller_total_changed`; with the relay delaying every answer, a second read during a pending one is `busy` (a
    read answers 200 with nulls, an import 503); the right import then succeeds; with the link cut, a read has nulls
    and an import is 503 `link_not_ready`. Nova asks `$GU` only on request: no `$GU` frame between the requests."""
    unit = three_phase
    # An open session with some energy first: the session opens once the boot lock's readings are over.
    _wait_session_wh(unit, 10)
    _vehicle_stops_asking(unit)
    relay_from = relay_len(unit)
    for _ in range(2):  # the idle session stands still
        before = _energy(unit)
        time.sleep(2)
    assert _energy(unit)["session_wh"] == before["session_wh"], "the session still counts while no charge runs"
    session = before["session_wh"]
    assert before["session_open"] and session > 0, before

    # A read: the controller's total, and what an import would set.
    first = wait_until(lambda: (d := _read(unit))["controller_total_wh"] is not None and d, timeout_s=30,
                       what="a `$GU` read", step_s=1.0)
    assert first["import_allowed"] is True, first
    total_before, controller = first["total_wh"], first["controller_total_wh"]
    assert controller > 0, first
    assert first["import_wh"] == controller * 3 + session, (first, session)
    assert _read(unit)["controller_total_wh"] == controller, "the simulator's total moved while paused"

    # Import.
    status, doc = api(unit, "POST", IMPORT, {"controller_total_wh": controller}, session=True, timeout=30)
    assert (status, doc) == (200, {"total_wh": controller * 3 + session}), (status, doc, first)
    state = _state(unit)["energy"]
    assert state["total_wh"] == controller * 3 + session and state["session_wh"] == session, state
    assert _read(unit)["import_allowed"] is False
    status, doc = api(unit, "POST", IMPORT, {"controller_total_wh": controller}, session=True, timeout=30)
    assert (status, _code(doc)) == (409, "import_not_allowed"), (status, doc)
    assert _state(unit)["energy"]["total_wh"] == controller * 3 + session, "a refused import changed the meter"

    # Reset: zeros, the session stays open, an import is allowed again.
    status, doc = api(unit, "POST", RESET, {"confirm": "nope"}, session=True, timeout=30)
    assert status == 400, (status, doc)
    status, doc = api(unit, "POST", RESET, {"confirm": "energy-reset"}, session=True, timeout=30)
    assert (status, doc) == (200, {"total_wh": 0}), (status, doc)
    state = _state(unit)["energy"]
    assert (state["total_wh"], state["session_wh"], state["session_open"]) == (0, 0, True), state
    allowed = _read(unit)
    assert allowed["import_allowed"] is True and allowed["total_wh"] == 0, allowed
    # The controller's total did not move; the open session is 0 Wh now.
    assert allowed["controller_total_wh"] == controller and allowed["import_wh"] == controller * 3, allowed

    # A total the installer did not confirm is refused and changes nothing.
    status, doc = api(unit, "POST", IMPORT, {"controller_total_wh": controller + 1}, session=True, timeout=30)
    assert (status, _code(doc)) == (409, "controller_total_changed"), (status, doc)
    assert _state(unit)["energy"]["total_wh"] == 0 and _read(unit)["import_allowed"] is True

    # busy: the relay delays every answer, a read is pending, a second one finds the slot taken. The pending one has its
    # answer unless several of Nova's own frames, delayed too, come first and use up its 5 s: then once more.
    for _ in range(3):
        pending = _read_while_another_is_pending(unit, controller)
        if pending["controller_total_wh"] is not None:
            break
    assert pending["controller_total_wh"] == controller, pending
    assert _state(unit)["energy"]["total_wh"] == 0, "the refused import changed the meter"

    # The import allowed again by the reset.
    status, doc = api(unit, "POST", IMPORT, {"controller_total_wh": controller}, session=True, timeout=30)
    assert (status, doc) == (200, {"total_wh": controller * 3}), (status, doc)
    assert _read(unit)["import_allowed"] is False

    # Nova asks `$GU` only for these requests: none arrives while nothing is asked.
    idle_from = relay_len(unit)
    time.sleep(25)
    assert _gu_frames(unit, idle_from) == 0, "Nova polled `$GU`"
    asked = _gu_frames(unit, relay_from)
    print(f"`$GU` frames to the controller during the whole test: {asked}")

    # link_not_ready: reset first so that an import is allowed, then cut the link.
    assert api(unit, "POST", RESET, {"confirm": "energy-reset"}, session=True, timeout=30)[0] == 200
    assert _control(unit["relay_ctl"], "cut 15") == "ok"
    wait_until(lambda: (s := try_state(unit)) and s["link"] == "down", timeout_s=40, what="the link down", step_s=0.5)
    down = _read(unit)
    assert down["controller_total_wh"] is None and down["import_wh"] is None and down["import_allowed"] is True, down
    status, doc = api(unit, "POST", IMPORT, {"controller_total_wh": controller}, session=True, timeout=30)
    assert (status, _code(doc)) == (503, "link_not_ready"), (status, doc)
    assert _state(unit)["energy"]["total_wh"] == 0
    wait_until(lambda: (s := try_state(unit)) and s["link"] == "up", timeout_s=150, what="the link back up", step_s=1.0)


# ---- 6.5 ---------------------------------------------------------------------------------------------------------

def test_off_behind_a_collecting_energy_store():
    """Spec `energy-meter` "Off during a meter save" and design D5/A11, task 6.5. The unit's map holds all six keys
    (installer, user, system, credentials, provisioning, energy) and is aged (`nova-nvs --aged-for-energy`) so that the
    next energy store collects garbage. An installer meter reset starts that store; an Off is sent as soon as the log
    shows it begun. The Off cannot pre-empt the store in flight, so it is stored after the whole collection: from the
    store's start to the stored Off is asserted at most 1000 ms (`OFF_STORED_BOUND_MS`) and the figure is recorded
    (design A11 estimated about 780 ms)."""
    with chain_unit(_image(), _artifacts("off-behind-energy"), emu_timeout="900s",
                    nvs_args=("--aged-for-energy",), secrets={"ap_psk": "aged-ap-psk-1"}) as unit:
        started = len(emu_log(unit))
        answered: list = []

        def reset() -> None:
            # A 409 `image_not_confirmed` (the image mark not stored yet) starts no store: try again.
            while True:
                status, doc = api(unit, "POST", RESET, {"confirm": "energy-reset"}, session=True, timeout=60)
                if not (status == 409 and _code(doc) == "image_not_confirmed"):
                    answered.append((status, doc))
                    return
                time.sleep(1)

        assert api(unit, "POST", "/debug/stats-reset", {})[0] == 200
        thread = threading.Thread(target=reset)
        thread.start()
        wait_until(lambda: "config: store Energy begins" in emu_log(unit)[started:], timeout_s=120,
                   what="the energy store", step_s=0.02)
        before_off = _uptime_ms(unit)
        status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})
        assert status == 200, (status, doc)
        thread.join(timeout=60)
        wait_until(lambda: USER_STORED.search(emu_log(unit)[started:]), timeout_s=30, what="the Off stored", step_s=0.2)
        text = emu_log(unit)[started:]
        flash = stats(unit)["flash"]
    assert answered and answered[0][0] == 200, answered
    energy = [s for s in stores(text) if s["key"] == "Energy"]
    assert energy and energy[0]["ok"] and energy[0]["erases"] == 1, \
        f"the energy store did not collect garbage: the aged image missed ({energy})"
    stored_at = stored_after(text, energy[0]["t0"])
    assert stored_at is not None, "the Off was not stored"
    figures = {"energy_store": energy[0], "off_stored_ms_after_the_store_began": stored_at - energy[0]["t0"],
               "off_stored_ms_after_the_request": stored_at - before_off, "off_seen_in_snapshot": off_latencies(text),
               "store_worst": flash["store_worst"], "core0_lag_worst_us": flash["core0_lag_worst_us"]}
    _figures("off-behind-energy", figures)
    assert stored_at >= energy[0]["t1"], f"the Off was stored inside the energy store: {figures}"
    assert figures["off_stored_ms_after_the_store_began"] <= OFF_STORED_BOUND_MS, figures
