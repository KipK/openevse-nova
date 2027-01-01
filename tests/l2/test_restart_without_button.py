"""L2: a restart of Nova on a controller without a front button (change m3-restart-without-button, task 1.5):
`test_reset.chain_unit` with the relay's `--no-button`, so `$FF B 0` gets `$NK` with its sequence id, as on the 9.x Wi-Fi
builds. One unit, tests in file order; the shedding stop is that of test_shedding.py (a broker and its house plant).

Oracles: `button_owned` and `paused_by` of the state, the boot line of the note, and Nova's `$FS`, `$FE`, `$SB`.

L2 evidence only. Switched on as test_shedding.py. About 4 minutes. Logs in `artifacts/restart-without-button/`.
"""
import os
import shutil
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing
from mqtt_support import Broker, nvs_args
from ota_chain import (NOTE_BOOT, ChainEmu, after_last_banner, control_frames, hold_in_state, last_note, login_token,
                       nova_pause_until, park_vehicle, post_json, run_upload, sim_state, state_doc, wait_confirmed,
                       wait_lock_released)
from shedding_support import Plant, Pub, Relay, put_shedding, sim_post, wait_for, wait_uptime
from test_http import wait_until
from test_reset import RESTART, chain_unit
from test_shedding import (ASLEEP, EV_A, _after_boot, _banners, _image, _live, _run_plant, _shedding,
                           _silent_and_paused)
from test_shedding import pytestmark  # noqa: F401  (the same switches)


@pytest.fixture(scope="module")
def unit():
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    work = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "restart-without-button"
    shutil.rmtree(work, ignore_errors=True)
    with Broker() as broker:
        args, secrets = nvs_args(broker)
        with chain_unit(_image(), work / "chain", emu_timeout="3600s", limit_ma=EV_A * 1000, nvs_args=args,
                        secrets=secrets or None, relay_args=("--no-button",)) as unit:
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


def _installer_restart(unit) -> None:
    wait_confirmed(ChainEmu(unit))
    banners = _banners(unit)
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    _after_boot(unit, banners)


def _note_at_boot(unit) -> str:
    return NOTE_BOOT.search(after_last_banner(ChainEmu(unit))).group(2)


def _frames_of_the_boot(unit) -> list[tuple[int, str]]:
    return control_frames(after_last_banner(ChainEmu(unit)))


def _resumed_alone(unit, mark: float) -> None:
    """Paused by Nova at every state read, then one `$FE`, the last run frame, 30 s after the start at the earliest."""
    relay = unit["relay"]
    nova_pause_until(ChainEmu(unit), lambda: any(b == "FE" for _, b in relay.commands(mark)), "Nova's `$FE`")
    assert _note_at_boot(unit) == "valid"
    frames = _frames_of_the_boot(unit)
    print(f"1.5 run frames of the new boot: {frames}")
    bodies = [b for _, b in frames]
    assert bodies.count("FE") == 1 and bodies[-1] == "FE" and frames[-1][0] >= 30_000, frames
    wait_for(unit, lambda s: s["status"]["kind"] in ("charging", "connected") and sim_state(ChainEmu(unit)) != ASLEEP,
             "the controller awake", 30)


def test_scenario_the_button_is_refused_twice_and_without_a_warning(unit):
    """`$FF B 0` is sent twice per sync and refused; the button is not owned, and no warning says so."""
    wait_for(unit, lambda s: s["status"]["kind"] == "charging", "the charge", 120)
    asked = [b for _, b in unit["relay"].commands() if b.startswith("FF")]
    assert asked == ["FF B 0"] * 2, asked
    assert state_doc(ChainEmu(unit))["button_owned"] is False
    assert "ButtonNotOwned" not in emu_log(unit)


def test_scenario_restart_during_a_shedding_stop_without_a_button(unit):
    """Load shedding stops the charge, an installer restarts the unit: the pause is Nova's from the first state on, and
    the charge resumes with nobody asking once shedding allows it."""
    _live(unit, 6240, fallback="stop")
    wait_lock_released(ChainEmu(unit))
    _silent_and_paused(unit)
    wait_until(lambda: last_note(after_last_banner(ChainEmu(unit))) not in (None, "clear"), timeout_s=20,
               what="the note set", step_s=0.5)
    mark = unit["relay"].ms(time.monotonic())
    _installer_restart(unit)
    _run_plant(unit, 6240)
    _resumed_alone(unit, mark)
    wait_for(unit, lambda s: s["status"]["kind"] == "charging", "charging again", 30)


def test_scenario_restart_during_a_user_pause_without_a_button(unit):
    """The user pauses, an installer restarts the unit: still a user pause, no wake in the first 60 s, then a Resume works."""
    emu, relay = ChainEmu(unit), unit["relay"]
    assert post_json(emu, "/api/v1/commands/pause", {})[0] == 200
    wait_for(unit, lambda s: s["status"].get("paused_by") == "user_pause" and sim_state(emu) == ASLEEP, "the user pause", 30)
    mark = relay.ms(time.monotonic())
    _installer_restart(unit)
    wait_uptime(unit, 60_000, step_s=1.0)
    assert _note_at_boot(unit) == "none"
    assert state_doc(emu)["status"]["paused_by"] == "user_pause"
    assert not {"FE", "SB"} & {b for _, b in relay.run_frames(mark)}, relay.run_frames(mark)
    assert post_json(emu, "/api/v1/commands/resume", {})[0] == 200
    relay.wait("FE", mark, 10)
    wait_for(unit, lambda s: s["status"]["kind"] == "charging", "charging after the Resume", 30)


def test_scenario_update_during_its_own_pause_without_a_button(unit):
    """An update holds a controller that nothing else holds, switches and restarts: the pause is Nova's, one `$FE`."""
    emu, relay = ChainEmu(unit), unit["relay"]
    unit["plant"].stop()
    put_shedding(unit, _shedding(enabled=False))
    sim_post(unit, "/api/ev/mode", {"direct_mode": False})
    park_vehicle(emu)
    wait_lock_released(emu)
    wait_confirmed(emu)
    app = _image().with_name(_image().name.replace(".merged.bin", ".bin"))
    banners, mark = _banners(unit), relay.ms(time.monotonic())
    result = run_upload(emu, app, login_token(emu), retry_busy=True)
    hold_in_state(emu)
    result["_thread"].join(timeout=400)
    assert result.get("status") == 202, result
    _after_boot(unit, banners)
    _resumed_alone(unit, mark)
