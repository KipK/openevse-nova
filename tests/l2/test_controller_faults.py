"""L2: the checks that fail at a start of the controller, and the way out of the fault (change
m3-cable-current-detection task 3.3 and m3-controller-installer-tools task 3.4 with its safety review, specs
`controller-settings`, `rapi-link`): which setting is turned off in which state, a pause asked during a start that
fails, the restart from a fault and with a stuck relay, the boot lock, and a controller that restarts in a loop.

One chain unit, a 9.x controller; the tests run in the order written. A fault is what the relay's model finds at its
next start (`selftest`, `ground`, `stuck-relay`, `cable short`, then `reboot`). Not modelled by the relay: the
controller's own delay timer (vflag 0x1000), so "boot lock off refused with the delay timer set" is L1 only. L2
evidence only, as test_controller_settings.py. Logs in `artifacts/controller_faults/`.
"""
import os
import threading
import time
from pathlib import Path

import pytest

from controller_support import Background, controller_unit, figures
from ota_chain import ChainEmu
from test_http import wait_until
from test_ota import curl_upload
from test_reset import BANNER, _login, _wait_reboot

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

NOVA_RESTART = "/api/v1/installer/restart"


def off(name: str) -> dict:
    return {name: False, "confirm": name}


@pytest.fixture(scope="module")
def unit():
    with controller_unit("controller_faults") as u:
        u.wait_lock_released()
        u.unplug()
        u.wait_controller("01")
        yield u


def written(u, body: dict, frames: list[str]) -> dict:
    start = u.mark()
    status, code, doc = u.put(body)
    assert status == 200, (status, code, doc)
    assert u.writes(start) == frames, (body, u.writes(start))
    return doc


def not_written(u, body: dict, code: str) -> None:
    start = u.mark()
    answer = u.put(body)
    assert answer[:2] == (409, code), (body, answer)
    assert u.writes(start) == [], (body, u.writes(start))


def boot_notice(u, code: int) -> None:
    """The `$AB` of a start, with the state it ended in, and the `$AT` of a fault, as the controller source sends them
    (`rapi_proc.cpp` `sendBootNotification`). Injected: the relay's own `$AB` always says 0x00."""
    u.relay(f"inject esp $AB {code:02x} D9.0.0.legacy")
    if code:
        u.relay(f"inject esp $AT {code:02x} 01 32 4000")


def resume(u) -> None:
    """Mode Normal from a controller Nova's `$FS` has put to sleep, once its `$FE` has reached it (after the minimum
    off time): a restart before that would leave the controller asleep with no pause of this boot to end."""
    u.mode("normal")
    wait_until(lambda: u.relay_state()["evse_state"] != "fe", timeout_s=60, what="the pause ended", step_s=0.2)


def reboot(u, state: str, ab: int | None = None) -> None:
    """The controller restarts by itself and Nova reads `state`. `ab`: the post code, the fault of `state` by default.
    `ab=0` with a failing check says nothing of the fault: in mode Off Nova's `$FS` then writes over it (0xFE)."""
    code = int(state, 16)
    ab = (code if 0x04 <= code <= 0x11 else 0) if ab is None else ab
    start = u.mark()
    u.relay("reboot no-ab")
    boot_notice(u, ab)
    # Read after the resync that follows the `$AB`, not before it.
    wait_until(lambda: "GV" in (f := u.frames(start)) and f[f.index("GV"):].count("GS") >= 2, timeout_s=30,
               what="the resync after the reboot", step_s=0.3)
    u.wait_controller(state)
    if state == "01":  # asked for only in mode Normal: nothing is written until Nova has released the boot lock
        u.wait_lock_released()


def failing_start(u, code: int):
    """For a `$FR` of Nova's that never reaches the relay's model (`lose-fr`, set here): a pause asked during the start,
    which then fails with `code`, as the injected `$AB` says. The relay is not deaf meanwhile, so the states read
    during the wait are those of before."""
    u.relay("lose-fr")

    def during() -> None:
        sent = u.mark()
        u.mode("off")
        polls(u, sent, 1)
        boot_notice(u, code)
    return during


def polls(u, start: int, n: int = 3) -> None:
    wait_until(lambda: u.frames(start).count("GS") >= n, timeout_s=25, what=f"{n} polls", step_s=0.3)


def restart_when_allowed(u, then) -> tuple[int, str, dict]:
    """The restart, once 60 s have passed since the last one; `then` runs while it waits for the controller."""
    deadline = time.monotonic() + 70
    while True:
        start = u.mark()
        waiting = Background(u.restart)
        wait_until(lambda: "FR" in u.frames(start) or not waiting.thread.is_alive(), timeout_s=30,
                   what="`$FR` or an answer", step_s=0.02)
        if "FR" not in u.frames(start):
            status, code, doc = waiting.join()
            assert code in ("too_soon", "link_not_ready") and time.monotonic() < deadline, (status, code, doc)
            time.sleep(2)
            continue
        then()
        return waiting.join()


def test_scenario_failed_self_test_restarted_with_a_pause_asked(unit):
    """The restart from a failed self-test is 200 even though it fails again; Off asked during that start leaves the
    fault shown, with no `$FS` over it."""
    unit.relay("selftest fail")
    reboot(unit, "09")
    start = unit.mark()
    status, code, doc = restart_when_allowed(unit, failing_start(unit, 0x09))
    assert status == 200, (status, code, doc)
    unit.wait_controller("09")
    after = unit.mark()
    polls(unit, after)
    assert "FS" not in unit.frames(start), unit.frames(start)


def test_scenario_self_test_off_in_each_state(unit):
    """From its fault 0x09, from 0xFE after Nova's `$FS`, from 0x00 after `$FE`."""
    written(unit, off("gfi_self_test"), ["FF F 0"])
    reboot(unit, "fe")  # the check off: a start without a fault, asleep in mode Off
    unit.relay("menu selftest on")
    start = unit.mark()
    reboot(unit, "fe", ab=0)
    assert "FS" in unit.frames(start)
    written(unit, off("gfi_self_test"), ["FF F 0"])
    unit.relay("menu selftest on")
    unit.mode("normal")
    wait_until(lambda: unit.relay_state()["evse_state"] == "00", timeout_s=20, what="0x00 after `$FE`", step_s=0.1)
    if unit.relay_state()["locked"] == "1":
        not_written(unit, off("boot_lock"), "controller_state_unknown")
        print("boot lock off in 0x00 with the lock shown: refused")
    else:
        print("boot lock off in 0x00: NOT CHECKED, Nova had already released the lock")
    unit.wait_controller("00")
    written(unit, off("gfi_self_test"), ["FF F 0"])
    unit.relay("menu selftest on")
    unit.relay("selftest ok")
    reboot(unit, "01")


def test_scenario_short_cable_at_start(unit):
    """Detection off ends the loop, from 0x0F and from 0xFE after Nova's `$FS`."""
    written(unit, {"cable_detection": True}, ["FF P 1"])
    unit.relay("cable short")
    reboot(unit, "0f")
    start = unit.mark()
    written(unit, off("cable_detection"), ["FF P 0"])
    wait_until(lambda: unit.relay_state()["evse_state"] != "0f", timeout_s=10, what="the loop ended", step_s=0.2)
    unit.relay("cable 32")
    unit.wait_lock_released()  # until then the flag is shown and nothing is turned on
    unit.wait_controller(unit.relay_state()["evse_state"])
    written(unit, {"cable_detection": True}, ["FF P 1"])
    unit.mode("off")
    unit.wait_controller("fe")
    unit.relay("cable short")
    reboot(unit, "fe", ab=0)
    written(unit, off("cable_detection"), ["FF P 0"])
    unit.relay("cable 32")
    unit.wait_controller("fe")  # the loop ended: Nova, in mode Off, puts it to sleep
    resume(unit)
    unit.wait_controller("01")
    unit.wait_lock_released()


def test_scenario_ground_fault_at_start(unit):
    """0x07: cable detection is not its setting (409); the ground check off, with its warning."""
    written(unit, {"cable_detection": True}, ["FF P 1"])
    unit.relay("ground fail")
    reboot(unit, "07")
    not_written(unit, off("cable_detection"), "controller_state_unknown")
    written(unit, off("ground"), ["FF G 0"])
    wait_until(lambda: "safety_check_disabled" in unit.state()["warnings"], timeout_s=10, what="the warning",
               step_s=0.2)
    unit.relay("menu ground on")
    unit.relay("ground ok")
    reboot(unit, "01")


def test_scenario_stuck_relay(unit):
    """0x08: no `$FS` for a pause asked during the failed start; the check is turned off in 0x08 only; with it off the
    restart is refused, also after a restart of Nova."""
    unit.relay("stuck-relay on")
    reboot(unit, "08")
    start = unit.mark()
    status, code, doc = restart_when_allowed(unit, failing_start(unit, 0x08))
    assert status == 200, (status, code, doc)
    unit.wait_controller("08")
    after = unit.mark()
    polls(unit, after)
    assert "FS" not in unit.frames(start), unit.frames(start)
    unit.relay("stuck-relay off")
    reboot(unit, "fe")
    unit.relay("stuck-relay on")
    reboot(unit, "fe", ab=0)  # `$FS` over the fault: not the state in which the check is turned off
    not_written(unit, off("stuck_relay"), "controller_state_unknown")
    resume(unit)
    reboot(unit, "08")
    written(unit, off("stuck_relay"), ["FF R 0"])
    start = unit.mark()
    # 60 s after the restart above, the stuck relay is the reason.
    answer = wait_until(lambda: (lambda a: a if a[1] not in ("too_soon", "link_not_ready") else None)(unit.restart()),
                        timeout_s=70, what="the end of the 60 s", step_s=3)
    assert answer[:2] == (409, "stuck_relay"), answer
    assert unit.writes(start) == []
    reboot(unit, "01")
    unit.mode("off")
    unit.wait_controller("fe")
    banners = unit.console().count(BANNER)
    status, code, doc = unit.call("POST", NOVA_RESTART, {})
    assert status == 202, (status, code, doc)
    _wait_reboot(unit.raw, banners)
    wait_until(lambda: unit.state()["link"] == "up" and unit.state()["status"]["kind"] != "unknown", timeout_s=90,
               what="the link after Nova's restart", step_s=0.5)
    unit.auth = _login(unit.port, unit.host)
    start = unit.mark()
    assert unit.restart()[:2] == (409, "stuck_relay")
    assert unit.writes(start) == []
    unit.relay("stuck-relay off")
    unit.relay("menu relay on")


def test_scenario_boot_lock(unit):
    """Off at a start: done in mode Off. On again once Nova has released the lock still shown, then a restart of the
    controller: it starts locked and Nova releases it with `$SB`."""
    reboot(unit, "fe")
    assert unit.relay_state()["locked"] == "1", unit.relay_state()
    written(unit, off("boot_lock"), ["FF L 0"])
    assert unit.relay_state()["locked"] == "0"
    not_written(unit, {"boot_lock": True}, "controller_state_unknown")  # the flag is still shown
    resume(unit)
    unit.wait_controller("01")
    written(unit, {"boot_lock": True}, ["FF L 1"])
    start = unit.mark()
    status, code, doc = restart_when_allowed(unit, lambda: None)
    assert status == 200, (status, code, doc)
    assert unit.relay_state()["boot_lock"] == "1"
    unit.wait_lock_released()
    frames = unit.frames(start)
    after_fr = frames[frames.index("FR"):]
    assert "SB" in after_fr and "FE" not in after_fr[:after_fr.index("SB")], after_fr


def test_scenario_setting_saved_after_both_restarts_in_off(unit):
    """`charge-control` "Nova releases the boot lock during every pause", the case of the owner's charger (2026-12-29): in
    mode Off without a vehicle, the controller restarts, then Nova. The lock is released, nothing wakes the controller,
    and a setting can be saved."""
    resume(unit)
    unit.mode("off")
    unit.wait_controller("fe")
    start = unit.mark()
    reboot(unit, "fe")
    banners = unit.console().count(BANNER)
    assert unit.call("POST", NOVA_RESTART, {})[0] == 202
    _wait_reboot(unit.raw, banners)
    unit.wait_lock_released()
    unit.wait_controller("fe")
    unit.auth = _login(unit.port, unit.host)
    written(unit, {"max_current_ma": 14_000}, ["SC 14"])
    frames = unit.frames(start)
    assert "SB" in frames and "FE" not in frames, frames
    assert unit.state()["mode"] == "off"


def test_scenario_restart_loop_after_a_write(unit):
    """A controller that restarts again and again after a write: a new setting is refused, and an upload is accepted
    12 s later all the same. Last: the upload restarts Nova."""
    resume(unit)
    unit.wait_controller("01")
    figures(unit, "before the restart loop")
    stop = threading.Event()

    def loop():
        while not stop.is_set():
            unit.relay("reboot")
            stop.wait(0.6)

    unit.relay("delay 150")  # a resync of about a second, which a restart every 0.6 s never lets end
    start = unit.mark()
    first = Background(lambda: unit.put(off("diode"), timeout=30))
    wait_until(lambda: "FF D 0" in unit.frames(start), timeout_s=10, what="the write", step_s=0.01)
    thread = threading.Thread(target=loop, daemon=True)
    thread.start()
    try:
        print("the write a restart loop followed:", first.join()[:2], f"after {first.elapsed:.1f} s")
        second = unit.put(off("vent"))
        print("a new setting during the loop:", second[:2])
        assert second[:2] in ((409, "controller_state_unknown"), (503, "busy")), second
        time.sleep(max(0.0, 12.5 - (time.monotonic() - first.started)))
        image = os.environ["NOVA_L2_IMAGE"].replace(".merged.bin", ".bin")
        token = unit.auth["Authorization"].removeprefix("Bearer ")
        r = curl_upload(ChainEmu(unit.raw), Path(image), unit.raw["workdir"], token=token)
        assert r["status"] == 202, r
    finally:
        stop.set()
        thread.join(5)
        unit.relay("delay 0")
    assert unit.writes(start) == ["FF D 0"], unit.writes(start)
