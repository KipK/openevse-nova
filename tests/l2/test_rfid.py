"""L2: the badge reader and the permission by badge on the full chain (change `m4-rfid`, tasks 3.2 and 4.1; spec
`rfid-access`, design D2, D7). A unit of its own per test, the helpers of `rfid_support`.

L2 evidence only: esp-emu, a simulated reader, controller and vehicle. The PN532, the I2C bus and their errors are L3.
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1, esp32s3 only. Logs in `artifacts/rfid/`.
"""
import os
import re

import pytest

from console_support import api, emu_log, relay_len, stats, stats_reset
from rfid_support import (ANSWERS_LINE, BADGE_A, BADGE_B, FAILED_LINE, KNOWN_LINE, MIN_OFF_MS, UNKNOWN, access,
                          assert_console_private, assert_nothing_starts, assert_refused_by_the_gate, charge, cmds,
                          console_lines, guest_sleep, kind, present, reader, resume, rfid_unit, stop, wait_access,
                          wait_cmd, wait_vehicle_seen)
from test_http import http_request, wait_until
from test_reset import BANNER, CONFIRMED, RESET

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]


def _line_ms(unit, needle: str, after_ms: int) -> int:
    """The guest time of the first console line with `needle` from `after_ms` on."""
    def found():
        return next(((ms,) for ms, _ in console_lines(unit, re.escape(needle)) if ms >= after_ms), None)

    return wait_until(found, timeout_s=120, what=f"`{needle}`", step_s=0.2)[0]


def test_scenario_start_stop_and_restart_by_badge_alone(request):
    """A car plugged in waits and no `$FE` is sent. A known badge starts the charge; held for 15 s it is one
    presentation and the charge goes on; an unknown badge and a second known one change nothing; the first one again
    stops it, and once more starts it again. No HTTP or MQTT command is sent."""
    with rfid_unit(request.node.name, "required") as unit:
        assert_nothing_starts(unit, 0, 5000)

        charge(unit, BADGE_A)
        held_from = relay_len(unit)
        presented = emu_log(unit).count(KNOWN_LINE)
        guest_sleep(unit, 15_000)
        assert emu_log(unit).count(KNOWN_LINE) == presented, "a held badge counted again"
        assert "FS" not in cmds(unit, held_from) and kind(unit) == "charging"

        other_from = relay_len(unit)
        present(unit, UNKNOWN)
        present(unit, BADGE_B)
        guest_sleep(unit, 3000)
        assert "FS" not in cmds(unit, other_from) and access(unit) == "granted" and kind(unit) == "charging"

        stop(unit, BADGE_A)
        guest_sleep(unit, MIN_OFF_MS)
        charge(unit, BADGE_A)
        assert_console_private(unit)


def test_scenario_a_stalled_reader_is_reported_failed_after_10_s_and_recovers(request):
    """A poll that does not end: after 10 s without a completed one a remote Resume is refused at the gate. Once polls
    complete again the same Resume charges (remote start on), and any known badge stops it."""
    with rfid_unit(request.node.name, "remote") as unit:
        # First: with the vehicle still hidden by the boot lock a Resume is refused whatever the reader does.
        wait_vehicle_seen(unit)
        reader(unit, mode="stalled")
        guest_sleep(unit, 12_000)
        assert access(unit) == "reader_error"
        assert_refused_by_the_gate(unit)

        reader(unit)
        wait_access(unit, "waiting")
        start = relay_len(unit)
        status, doc = resume(unit)
        assert status == 200, (status, doc)
        wait_cmd(unit, start, "FE")
        wait_until(lambda: kind(unit) == "charging", timeout_s=180, what="charging", step_s=0.5)
        stop(unit, BADGE_B)


def test_scenario_a_stuck_line_is_reported_failed_and_a_badge_left_there_starts_nothing(request):
    """Every poll fails, blocking core 0 as the clearing of a stuck bus does: the failure is reported after 10 s
    without a completed poll and within 11 s, and no start is granted. When the reader answers again with a known badge already on it,
    nothing starts before it was removed and presented again."""
    with rfid_unit(request.node.name, "remote") as unit:
        # First: with the vehicle still hidden by the boot lock a Resume is refused whatever the reader does.
        wait_vehicle_seen(unit)
        stats_reset(unit)
        reader(unit, BADGE_A, "failed")
        stuck_ms = _line_ms(unit, "hooks: reader Failed", 0)
        failed_after = _line_ms(unit, FAILED_LINE, stuck_ms) - stuck_ms
        # The spec's 10 to 11 s count from the last completed poll, which is before the hook's line, by up to the
        # 250 ms between polls: counted from the line, the figure can only be that much shorter.
        print(f"the reader reported failed {failed_after} ms after the line got stuck")
        assert 9_400 <= failed_after <= 11_000, failed_after
        lag_us = stats(unit)["flash"]["core0_lag_worst_us"]
        print(f"longest core 0 executor lag with a stuck line: {lag_us} us")
        # Each try blocks 50 ms, as the clearing of the bus does: 49 ms measured.
        assert lag_us < 100_000, lag_us
        assert_refused_by_the_gate(unit)
        assert len(console_lines(unit, FAILED_LINE)) == 1

        start = relay_len(unit)
        presented = emu_log(unit).count(KNOWN_LINE)
        reader(unit, BADGE_A)
        _line_ms(unit, ANSWERS_LINE, stuck_ms)
        guest_sleep(unit, 5000)
        assert emu_log(unit).count(KNOWN_LINE) == presented, "a badge lying there was presented"
        assert_nothing_starts(unit, start, 1000)

        charge(unit, BADGE_A)


def test_scenario_a_tap_during_a_factory_reset_starts_nothing(request):
    """The reset latch is taken and the erase held (`/debug/config-delay`): a known badge presented then gives no
    permission and sends no `$FE` up to the restart."""
    with rfid_unit(request.node.name, "required") as unit:
        # Past the minimum off time of the boot's pause: a start wrongly accepted would be sent at once, not deferred
        # past the restart.
        guest_sleep(unit, MIN_OFF_MS)
        status, doc = api(unit, "POST", "/debug/config-delay", {"ms": 5000})
        assert status == 200, (status, doc)
        log_from, start = len(emu_log(unit)), relay_len(unit)
        banners = emu_log(unit).count(BANNER)
        status, _, doc = http_request(unit["port"], "POST", RESET,
                                      headers={"Content-Type": "application/json", **unit["auth"]}, body=CONFIRMED,
                                      timeout=40)
        assert (status, doc) == (202, {}), (status, doc)
        reader(unit, BADGE_A)
        wait_until(lambda: KNOWN_LINE in emu_log(unit)[log_from:], timeout_s=30, what="the tap", step_s=0.1)
        guest_sleep(unit, 500)
        assert access(unit) != "granted"
        wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=180, what="the unit to restart")
        console = emu_log(unit)[log_from:]
        assert KNOWN_LINE in console[:console.find(BANNER)], "the tap did not reach the reset unit: nothing tested"
        assert "FE" not in cmds(unit, start), cmds(unit, start)
        assert_console_private(unit)
