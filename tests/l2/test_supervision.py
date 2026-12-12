"""L2: the hardware watchdog of firmware/esp32 over the full chain (change m1-firmware-integration, task 6.1, design
D9; spec `firmware-runtime` "Control core hangs": "the firmware restarts within 15 s of the stall and the RAPI link
resynchronises without assuming that charging stopped").

Chain: `test_reset.chain_unit` (simulator behind nova-rapi-relay `--augment`, esp-emu, a commissioned, claimed, mode
Normal unit with a vehicle asking for charge), once per core layout (the `test` image, and the same image built
`force-single-core`, design D16). Once the charge runs, `POST /debug/hang` stops the control turn for good; the
TIMG0 watchdog restarts Nova (`test_hooks.assert_watchdog_restart`: feed stopped after 10 s, reset 5 s after the
last feed, within 15 s of the hang, watchdog reset cause at the next boot), the link resyncs, Nova sends no `$FS`
from the hang on, and the charge is still running after the resync. Before the hang the test also checks the 10 s control-stack lines (task 3.3: counter
rising, high-water <= 50 % of the painted window). The 8 s stall that must not restart the unit is `test_hooks.py::test_scenario_stall_blocks_the_control_turn_and_core_0_keeps_serving`, in both layouts.

L2 only: esp-emu models the timer-group watchdogs (its FEATURES.md "the timer groups and their watchdogs"), and the
timing is read from the guest's clock. The real chip, and a hang that spins the single-core control thread (which
starves core 0: reset within 5 s), are L3 (task 9.4). Switched on by NOVA_L2_HTTP=1 and NOVA_L2_CONTROL=1, esp32s3
only. Logs in `artifacts/supervision/`.
"""
import os
import time
from pathlib import Path

import pytest

from test_hooks import BANNER, assert_core1_headroom_and_progress, assert_watchdog_restart, core1_samples
from test_http import http_request, wait_until
from test_reset import CHARGE_WAIT_S, REBOOT_WAIT_S, _log, _relay_cmds_from, _state, chain_unit

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]


@pytest.fixture(params=["dual", "single"])
def charging(request):
    env = "NOVA_L2_IMAGE" if request.param == "dual" else "NOVA_L2_SINGLE_IMAGE"
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "supervision" / \
        request.param
    with chain_unit(Path(os.environ.get(env, "")), workdir) as unit:
        wait_until(lambda: _state(unit["port"])["status"]["kind"] == "charging", timeout_s=CHARGE_WAIT_S,
                   what="the charge to start", step_s=2)
        yield unit


def _assert_core1_progress_before_the_hang(unit, layout: str) -> None:
    """Task 3.3 (design D14), after scenario 1 (the resync that ends in the charge): over the running charge the
    core-1 progress counter logged every 10 s rises from line to line and the control stack high-water stays at
    most 50 % of its window, on the dual layout (core 1, 8 KB) and on the single-core thread (12 KB). Read from the
    console of the run the hang test uses anyway, so the check costs no extra emulator run."""
    text = wait_until(lambda: (lambda t: t if len(core1_samples(t)) >= 3 else None)(_log(unit)),
                      timeout_s=90, what="three control-stack lines", step_s=2)
    assert_core1_headroom_and_progress(text, layout)
    print(f"control stack and progress counter ({layout}): {core1_samples(text)}")


def test_scenario_control_core_hangs_during_a_charge(charging, request):
    unit = charging
    _assert_core1_progress_before_the_hang(unit, request.node.callspec.params["charging"])
    console_from = len(_log(unit))
    relay_from = len(unit["relay_log"].read_text(errors="replace"))
    status, _, doc = http_request(unit["port"], "POST", "/debug/hang", headers={"Content-Type": "application/json"})
    assert status == 200, (status, doc)

    def resynced() -> str | None:
        console = _log(unit)[console_from:]
        reboot = console.find(BANNER)
        return console if reboot >= 0 and "Link(Up)" in console[reboot:] else None

    console = wait_until(resynced, timeout_s=REBOOT_WAIT_S, what="the watchdog restart and the resync", step_s=0.5)
    assert_watchdog_restart(console)
    # Still charging after the resync: Nova took the controller's state as it found it.
    state = wait_until(lambda: (lambda s: s if s["status"]["kind"] == "charging" else None)(_state(unit["port"])),
                       timeout_s=60, what="the charging state after the restart", step_s=1)
    time.sleep(3)  # a few link periods after the resync
    cmds = _relay_cmds_from(unit, relay_from)
    print(f"Nova's commands from the hang to the end: {cmds}")
    assert "GV" in cmds and "GS" in cmds[cmds.index("GV"):], cmds
    assert "FS" not in cmds, f"a `$FS` after the watchdog restart: {cmds}"
    assert state["mode"] == "normal", state
