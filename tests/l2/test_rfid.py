"""L2: the badge reader and the permission by badge on the full chain (change `m4-rfid`, task 3.2; spec `rfid-access`
"A held badge counts once" and "Reader failure prevents new starts only", design D7), on `test_reset.chain_unit`: the
access record of `nova-nvs --rfid remote` (a badge needed, a remote start allowed, two made-up badges) and the `test`
image, whose reader is simulated and driven by `POST /debug/rfid`. One unit, in file order; the last test resets it.

The oracles are the closed gates of `GET /api/v1/state`, Nova's frames at the relay (`$FE`, `$FS`) and the console lines
`rfid: ...`. A remote Resume needs a working reader, so it also says how the reader is judged (the state says nothing
of it before task 3.4). The times of the console lines and `uptime_ms` are the guest's: esp-emu runs at its own speed.

L2 evidence only: esp-emu, a simulated reader, controller and vehicle. The PN532, the I2C bus and their errors are L3.
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1, esp32s3 only. Logs in `artifacts/rfid/`.
"""
import os
import re
import time
from pathlib import Path

import pytest

from console_support import (api, bodies, emu_log, relay_len, relay_text, state, stats, stats_reset, wait_kind,
                             without_timestamps)
from test_http import http_request, wait_until
from test_reset import BANNER, CHARGE_WAIT_S, CONFIRMED, RESET, chain_unit

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

# `nova-nvs` `RFID_FIXTURE_BADGES`, and a number no badge of the list has.
BADGE_A, BADGE_B, UNKNOWN = "04a1b2c3d4e5f6", "5a6b7c8d", "c0ffee11"
KNOWN_LINE, UNKNOWN_LINE = "rfid: badge presented, known: true", "rfid: badge presented, known: false"
FAILED_LINE, ANSWERS_LINE = "rfid: the reader failed", "rfid: the reader answers"
RESUME = "/api/v1/commands/resume"
# Long enough for three empty polls spanning 1 s (design D7), with the 250 ms between polls.
CLEAR_MS = 1500
# The controller's off time before Nova enables it again (charge-control D11), and a margin.
MIN_OFF_MS = 31_000


@pytest.fixture(scope="module")
def unit():
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "rfid"
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), workdir, emu_timeout="1500s",
                    nvs_args=("--rfid", "remote")) as unit:
        yield unit


# ---- helpers -------------------------------------------------------------------------------------------------------

def _reader(unit, badge: str | None = None, reader: str = "ok") -> None:
    status, doc = api(unit, "POST", "/debug/rfid", {"reader": reader, "badge": badge})
    assert (status, doc) == (200, {"badge": badge is not None}), (status, doc)


def _guest_ms(unit) -> int:
    return stats(unit)["uptime_ms"]


def _guest_sleep(unit, ms: int) -> None:
    until = _guest_ms(unit) + ms
    wait_until(lambda: _guest_ms(unit) >= until, timeout_s=300, what=f"{ms} ms of guest time", step_s=0.2)


def _present(unit, badge: str) -> None:
    """A clear field, then `badge` in it; returns once Nova saw the presentation."""
    _reader(unit)
    _guest_sleep(unit, CLEAR_MS)
    line = UNKNOWN_LINE if badge == UNKNOWN else KNOWN_LINE
    seen = emu_log(unit).count(line)
    _reader(unit, badge)
    wait_until(lambda: emu_log(unit).count(line) == seen + 1, timeout_s=30, what=f"`{line}`", step_s=0.1)


def _closed(unit) -> bool:
    return "rfid" in state(unit)["closed_gates"]


def _cmds(unit, start: int) -> list[str]:
    return bodies(relay_text(unit, start))


def _wait_cmd(unit, start: int, cmd: str, timeout_s: float = CHARGE_WAIT_S) -> None:
    wait_until(lambda: cmd in _cmds(unit, start), timeout_s=timeout_s, what=f"`${cmd}`", step_s=0.3)


def _stop(unit, badge: str) -> None:
    """`badge` ends the permission: the gate closes and the controller is paused."""
    start = relay_len(unit)
    _present(unit, badge)
    _wait_cmd(unit, start, "FS", 60)
    wait_until(lambda: _closed(unit), timeout_s=30, what="the RFID gate closed", step_s=0.3)
    wait_until(lambda: state(unit)["status"]["kind"] != "charging", timeout_s=60, what="the charge stopped")


def _resume(unit) -> tuple[int, dict]:
    return api(unit, "POST", RESUME, {})


def _assert_refused_by_the_gate(unit) -> None:
    start = relay_len(unit)
    status, doc = _resume(unit)
    assert (status, doc["error"]["code"]) == (409, "gate_closed") and "rfid" in doc["error"]["gates"], (status, doc)
    _guest_sleep(unit, 2000)
    assert "FE" not in _cmds(unit, start) and _closed(unit)


def _line_ms(unit, needle: str, start: int) -> int:
    """The guest time of the first console line with `needle` after offset `start`."""
    def found() -> int | None:
        for line in emu_log(unit)[start:].splitlines():
            m = re.match(r"^ *(\d+) ", line)
            if m and needle in line:
                return int(m.group(1))
        return None

    return wait_until(lambda: (ms := found()) is not None and (ms,), timeout_s=120, what=f"`{needle}`", step_s=0.2)[0]


def _assert_network_answers(unit) -> None:
    for _ in range(10):
        before = time.monotonic()
        status, _, _ = http_request(unit["port"], "GET", "/api/v1/state", timeout=10)
        assert status == 200 and time.monotonic() - before < 5.0, (status, time.monotonic() - before)


# ---- scenarios -----------------------------------------------------------------------------------------------------

def test_scenario_a_badge_is_needed_and_a_held_one_counts_once(unit):
    """A car plugged in waits: the RFID gate is closed and no `$FE` is sent. A known badge starts the charge; held
    for 15 s it is one presentation and the charge goes on. An unknown badge and a second known one change nothing;
    the first one presented again stops the charge."""
    wait_until(lambda: _closed(unit), timeout_s=60, what="the RFID gate closed", step_s=0.3)
    _guest_sleep(unit, 5000)
    assert "FE" not in _cmds(unit, 0)

    start = relay_len(unit)
    _present(unit, BADGE_A)
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    assert "FE" in _cmds(unit, start) and not _closed(unit)

    held_from = relay_len(unit)
    presented = emu_log(unit).count(KNOWN_LINE)
    _guest_sleep(unit, 15_000)
    assert emu_log(unit).count(KNOWN_LINE) == presented, "a held badge counted again"
    assert "FS" not in _cmds(unit, held_from) and state(unit)["status"]["kind"] == "charging"

    other_from = relay_len(unit)
    _present(unit, UNKNOWN)
    _present(unit, BADGE_B)
    _guest_sleep(unit, 3000)
    assert "FS" not in _cmds(unit, other_from) and not _closed(unit)
    assert state(unit)["status"]["kind"] == "charging"

    _stop(unit, BADGE_A)


def test_scenario_a_stalled_reader_is_reported_failed_after_10_s_and_recovers(unit):
    """A poll that does not end: after 10 s without a completed one a remote Resume is refused at the gate, while
    the network answers. Once polls complete again the same Resume charges, and any known badge stops it."""
    _guest_sleep(unit, MIN_OFF_MS)
    _reader(unit, reader="stalled")
    _guest_sleep(unit, 12_000)
    _assert_network_answers(unit)
    _assert_refused_by_the_gate(unit)

    _reader(unit)
    _guest_sleep(unit, 2000)
    start = relay_len(unit)
    status, doc = _resume(unit)
    assert status == 200, (status, doc)
    _wait_cmd(unit, start, "FE")
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    _stop(unit, BADGE_B)


def test_scenario_a_stuck_line_is_reported_failed_and_a_badge_left_there_starts_nothing(unit):
    """Every poll fails, blocking core 0 as the clearing of a stuck bus does: the failure is reported after 10 s and
    within one retry more, the network answers and no start is granted. When the reader answers again with a known
    badge already on it, nothing starts before it was removed and presented again."""
    _guest_sleep(unit, MIN_OFF_MS)
    log_from = len(emu_log(unit))
    stats_reset(unit)
    _reader(unit, BADGE_A, "failed")
    failed_after = _line_ms(unit, FAILED_LINE, log_from) - _line_ms(unit, "hooks: reader Failed", log_from)
    # From the last completed poll, at most 250 ms and one poll before the hook; a try every 5 s.
    print(f"the reader reported failed {failed_after} ms after the line got stuck")
    assert 9_400 <= failed_after <= 16_000, failed_after
    _assert_network_answers(unit)
    lag_us = stats(unit)["flash"]["core0_lag_worst_us"]
    print(f"longest core 0 executor lag with a stuck line: {lag_us} us")
    assert lag_us < 500_000, lag_us
    _assert_refused_by_the_gate(unit)
    assert emu_log(unit)[log_from:].count(FAILED_LINE) == 1

    answered_from, start = len(emu_log(unit)), relay_len(unit)
    presented = emu_log(unit).count(KNOWN_LINE)
    _reader(unit, BADGE_A)
    _line_ms(unit, ANSWERS_LINE, answered_from)
    _guest_sleep(unit, 5000)
    assert emu_log(unit).count(KNOWN_LINE) == presented, "a badge lying there was presented"
    assert "FE" not in _cmds(unit, start) and _closed(unit)

    _present(unit, BADGE_A)
    _wait_cmd(unit, start, "FE")
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    _stop(unit, BADGE_A)


def test_scenario_a_tap_during_a_factory_reset_starts_nothing(unit):
    """The reset latch is taken and the erase held (`/debug/config-delay`): a known badge presented then sends no
    `$FE` up to the restart. Last of the file: no badge number was ever in the console."""
    _guest_sleep(unit, MIN_OFF_MS)
    _reader(unit)
    _guest_sleep(unit, CLEAR_MS)
    status, doc = api(unit, "POST", "/debug/config-delay", {"ms": 2000})
    assert status == 200, (status, doc)
    log_from, start = len(emu_log(unit)), relay_len(unit)
    banners = emu_log(unit).count(BANNER)
    status, _, doc = http_request(unit["port"], "POST", RESET, headers={"Content-Type": "application/json",
                                                                        **unit["auth"]}, body=CONFIRMED, timeout=40)
    assert (status, doc) == (202, {}), (status, doc)
    _reader(unit, BADGE_A)
    wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=180, what="the unit to restart")
    console = emu_log(unit)[log_from:]
    reboot = console.find(BANNER)
    assert KNOWN_LINE in console[:reboot], "the tap did not reach the reset unit: nothing tested"
    before_restart = _cmds(unit, start)
    assert "FE" not in before_restart, before_restart

    text = without_timestamps(emu_log(unit)).lower()
    for number in (BADGE_A, BADGE_B, UNKNOWN):
        spaced = ", ".join(f"{int(number[i:i + 2], 16)}" for i in range(0, len(number), 2))
        assert number not in text and spaced not in text, "a badge number is in the console"
