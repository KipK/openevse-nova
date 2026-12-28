"""L2: the reader under load (change `m4-rfid`, tasks 4.1 and 4.2): stalled during HTTP load and an authorized charge,
in both core layouts, and a flood of taps. A unit of its own per test.

The flood runs 120 s of guest time: what bounds the rate is that no two `$FE` are closer than the 30 s minimum off
time, so at most 20 fit in any 600 s.

L2 evidence only: esp-emu's timing, not the chip's. Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1,
esp32s3 only; the single-core case needs NOVA_L2_SINGLE_IMAGE (`build.sh test esp32s3 -- --features
force-single-core`).
"""
import os
import threading

import pytest

from console_support import emu_log, plug_and_charge, relay_len, sim, stats, stats_reset
from rfid_support import (BADGE_A, KNOWN_LINE, access, assert_nothing_starts, charge, cmds, console_lines, guest_ms,
                          guest_sleep, kind, reader, rfid_unit, wait_access)
from test_http import http_request, wait_until

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

# `rapi::link`'s reply timeout: the bound the other load tests hold the gap between frames to.
REPLY_TIMEOUT_MS = 2000
# Four clients 0.2 s apart, about 20 requests a second as `test_isolation`. Unpaced clients flood the unit with
# connections it refuses, and core 0 is then more than 1 s late, without the reader and on an image without it.
PACE_S = 0.2
PHASE_MS = 15_000
LAG_MAX_US = 50_000


def _image(layout: str) -> str:
    env = "NOVA_L2_IMAGE" if layout == "dual" else "NOVA_L2_SINGLE_IMAGE"
    path = os.environ.get(env, "")
    if not path:
        if os.environ.get("NOVA_L2_STRICT") == "1":
            pytest.fail(f"{env} not set")
        pytest.skip(f"{env} not set")
    return path


def _read_state(unit, done: threading.Event, answers: dict):
    while not done.is_set():
        try:
            status = http_request(unit["port"], "GET", "/api/v1/state", timeout=10)[0]
        except OSError:
            status = "refused"
        answers[status] = answers.get(status, 0) + 1
        done.wait(PACE_S)


def _under_load(unit, name: str) -> int:
    """`PHASE_MS` of guest time with four clients reading the state: the network answers, the frames keep their timing
    and the executor of core 0 is never late. Returns the worst lag (us)."""
    done, answers = threading.Event(), {}
    stats_reset(unit)
    until = guest_ms(unit) + PHASE_MS
    clients = [threading.Thread(target=_read_state, args=(unit, done, answers), daemon=True) for _ in range(4)]
    for client in clients:
        client.start()
    try:
        # `wait_until` asks again when the busy server drops the connection.
        wait_until(lambda: guest_ms(unit) >= until, timeout_s=300, what=f"{name}: load", step_s=0.5)
    finally:
        done.set()
        for client in clients:
            client.join(timeout=30)
    figures = stats(unit)
    lag_us = figures["flash"]["core0_lag_worst_us"]
    gap_ms, trip_ms = figures["rapi"]["gap_worst_ms"], figures["rapi"]["round_trip_worst_ms"]
    stack = figures["stack"]
    print(f"{name}: {answers} answers, rapi gap {gap_ms} ms, round trip {trip_ms} ms, core 0 lag {lag_us} us, main "
          f"stack {stack['main_total'] - stack['main_used']} B free, heap lowest {figures['heap']['min_free']}")
    assert answers.get(200, 0) >= 100, answers
    assert 0 < gap_ms < REPLY_TIMEOUT_MS and lag_us < LAG_MAX_US, (name, gap_ms, lag_us)
    return lag_us


@pytest.mark.parametrize("layout", ["dual", "single"])
def test_scenario_a_stalled_reader_under_load(request, layout):
    """The reader stalls during an authorized charge while four clients read the state: the charge goes on, the
    network answers and the frames and core 0 keep their timing, as with a working reader just before. Nothing that was
    in front of the reader meanwhile is granted later."""
    with rfid_unit(request.node.name, image=_image(layout)) as unit:
        charge(unit)
        _under_load(unit, f"{layout}, reader ok")
        start = relay_len(unit)
        reader(unit, mode="stalled")
        _under_load(unit, f"{layout}, reader stalled")
        assert access(unit) == "granted" and kind(unit) == "charging" and "FS" not in cmds(unit, start)

        # Unplugged while the reader is stalled: no permission, and none waits for the reader.
        sim(unit, "/api/ev/disconnect")
        wait_access(unit, "reader_error", 90)
        start = relay_len(unit)
        plug_and_charge(unit)
        reader(unit, BADGE_A, "stalled")
        guest_sleep(unit, 3000)
        presented = emu_log(unit).count(KNOWN_LINE)
        reader(unit, BADGE_A)
        wait_access(unit, "waiting")
        assert_nothing_starts(unit, start, 5000)
        assert emu_log(unit).count(KNOWN_LINE) == presented, "a badge lying there was presented"


def test_scenario_a_flood_of_taps(request):
    """A badge presented again and again for 120 s: each presentation starts or stops, and two `$FE` are never closer
    than the minimum off time."""
    with rfid_unit(request.node.name, emu_timeout="1500s") as unit:
        presented = emu_log(unit).count(KNOWN_LINE)
        end = guest_ms(unit) + 120_000
        while guest_ms(unit) < end:
            reader(unit)
            guest_sleep(unit, 1300)
            reader(unit, BADGE_A)
            guest_sleep(unit, 500)
        taps = emu_log(unit).count(KNOWN_LINE) - presented
        enables = [ms for ms, _ in console_lines(unit, r"rapi: \d+ TX \$FE\b")]
        gaps = [b - a for a, b in zip(enables, enables[1:])]
        print(f"{taps} presentations, {len(enables)} $FE, gaps {gaps} ms")
        assert taps >= 30, f"only {taps} presentations: no flood"
        assert enables and all(gap >= 30_000 for gap in gaps), (enables, gaps)
        wait_until(lambda: access(unit) in ("waiting", "granted"), timeout_s=30, what="a readable state")
