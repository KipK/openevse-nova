"""L2: the figures of a download (change `m6-github-update`, task 4.2; designs D4b and D5; specs `firmware-update`, "Off
during a held update with a starved cache", and `tls-client`), with one and two event streams of other pages, on two
cores and with the single-core image: how long an Off takes to be stored while sectors are written and while the next
connection opens, the longest gap between two RAPI frames, the lowest heap, the stack. Then the age of the hold at the
switch and at the restart of a long download.

Each unit is on the chain of `test_reset.chain_unit`, with a vehicle that waits plugged in and no hot line in the read
cache of its settings map. That map collects garbage at the first store, and then every 150 or so: one unit for each
place of that slowest store. The site is under the P-384 authority, so a handshake verifies three signatures and a
proof: esp-emu computes them faster than the board does (test_tls_timing.py), and the board decides.

L2 evidence only. Needs NOVA_L2_HTTP=1, NOVA_L2_MQTT=1, NOVA_L2_SNTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1 and, for
one core, NOVA_L2_SINGLE_IMAGE. Logs and `figures.json` in `artifacts/download-timing/`.
"""
import contextlib
import json
import os
import random
import re
import shutil
import time
from pathlib import Path

import pytest

from download_support import (OPENS, RUNS, SNTP_PORT, failed, images_of_the_site, ready_site, received, start, times,
                              update_over, wait_received)
from mqtt_support import STACK_BOUND, Broker, main_stack_high_water, nvs_args, wait_state
from nvs_support import SECTOR
from ota_chain import (ARTIFACTS, GATES_EVENT, HOLD_PROVEN, UPDATE_GATE_BIT, USER_STORED, ChainEmu, banners,
                       park_vehicle, post_json, stats, uptime_ms, wait_lock_released, wait_log)
from ota_store import AGED, MIN_FREE_FLOOR
from sntp_server import SntpServer
from test_flash_churn import OBSERVED_OFF, stores
from test_http import wait_until
from test_mqtt_off_store import _Stream
from test_ota import _log
from test_reset import chain_unit
from tls_support import GATEWAY, P384_ROOT

pytestmark = [*RUNS, *(pytest.mark.skipif(os.environ.get(name) != "1", reason=f"{name} not set")
                       for name in ("NOVA_L2_CONTROL", "NOVA_L2_AUGMENT"))]
WORKDIR = ARTIFACTS / "download-timing"
OFF_STORED_MS = 5000
RAPI_GAP_MS = 2000  # the time the link gives a reply
HOLD_MAX_MS, DOWNLOAD_MAX_MS, RESTART_WAITS_MS = 400_000, 300_000, 60_000
# The signatures are computed in one go of 500 ms, which starts 100 to 200 ms after the ClientHello. A command sent
# during it is read at its end. One sent before it, as the second one here, has its store done first.
AFTER_HELLO_S = (0.3, 0, 0.2)
MET_MS = 100  # of a computation that the command waited for: well over the 20 to 40 ms that it takes by itself
# On a slow runner the three Offs above can all be stored before the computation starts (CI run 53138386024): more
# openings, until one Off meets it. Each one takes sectors of the download, which must still run after the last Off.
MORE_AFTER_HELLO_S = (0.5, 0.8, 0.4, 1.0)
OPENING_SECTORS, WRITING_SECTORS = 60, 160  # left for one more opening, and for the three Offs of "writing"
HELD = re.compile(r"^\s*(\d+) INFO\s+\S+: hooks: core 0 held for (\d+) ms$", re.M)
OVER = re.compile(r"^\s*(\d+) INFO\s+\S+: hooks: handshake over, 3 signatures$", re.M)
FIGURES: dict = {}


@pytest.fixture(scope="module")
def images():
    shutil.rmtree(WORKDIR, ignore_errors=True)
    WORKDIR.mkdir(parents=True)
    yield images_of_the_site()
    (WORKDIR / "figures.json").write_text(json.dumps(FIGURES, indent=1) + "\n")


@contextlib.contextmanager
def _unit(images, layout: str, name: str):
    merged = images["a_merged"] if layout == "dual" else Path(os.environ["NOVA_L2_SINGLE_IMAGE"])
    with Broker() as broker, SntpServer(SNTP_PORT, ["good"]):
        mqtt, secrets = nvs_args(broker)
        with chain_unit(merged, WORKDIR / name, emu_timeout="1800s", secrets=secrets or None,
                        nvs_args=("--sntp-server", GATEWAY, *AGED, *mqtt)) as raw:
            emu = ChainEmu(raw)
            wait_lock_released(emu)
            park_vehicle(emu)
            wait_state(raw, "connected", 90)
            yield emu


def _set(unit, mode: str) -> tuple[str, int]:
    """The command, and its store: the console of meanwhile, and after how long the command was answered (ms)."""
    mark, sent = len(_log(unit)), time.monotonic()
    assert post_json(unit, "/api/v1/commands/mode", {"mode": mode})[0] == 200
    answered_ms = int((time.monotonic() - sent) * 1000)
    wait_log(unit, USER_STORED, mark, timeout_s=30, step_s=0.05)
    return _log(unit)[mark:], answered_ms


def _off(unit) -> dict:
    """An Off, then the mode of before. When the unit took it (`given`) and had stored it (`stored`), in its ms, and
    `held_ms`: how long a computation held core 0 between the sending of the command (before the unit took it, by the
    time of its answer) and the end of its store."""
    text, answered_ms = _set(unit, "off")
    given, stored = int(OBSERVED_OFF.search(text)[2]), int(USER_STORED.search(text)[1])
    held = [(int(m[1]) - int(m[2]), int(m[1])) for m in HELD.finditer(text)]
    store = next(s for s in stores(text) if s["key"] == "User")
    _set(unit, "normal")
    return {"given": given, "stored": stored, "collects": store["erases"] == 1,
            "held_ms": sum(max(0, min(to, stored) - max(at, given - answered_ms)) for at, to in held)}


def _off_while_writing(unit, rng: random.Random) -> dict:
    """`ms`: from before the command, so never too low."""
    wait_received(unit, received(unit) + rng.randrange(1, 12) * SECTOR)
    since = uptime_ms(unit)
    off = _off(unit)
    return {"ms": off["stored"] - since, **off}


def _off_while_opening(unit, site, after_hello_s: float) -> dict:
    """The connection is cut. The Off is sent this long after the ClientHello of the next one. `ms`: from the beginning
    of that handshake."""
    hellos, mark = site.hellos, len(_log(unit))
    site.cuts = [received(unit) + 6 * SECTOR]
    wait_until(lambda: site.hellos > hellos, timeout_s=60, what="the next ClientHello", step_s=0.005)
    time.sleep(after_hello_s)
    off = _off(unit)
    began, over = times(_log(unit)[mark:], OPENS)[0], int(wait_log(unit, OVER, mark, timeout_s=10)[1])
    return {"after_hello_s": after_hello_s, "ms": off["stored"] - began, "during": began < off["given"] < over, **off}


def _offs_while_opening(unit, site, sectors: int, reserve: int) -> list[dict]:
    """The Offs of `AFTER_HELLO_S`, then those of `MORE_AFTER_HELLO_S` while none has met a computation and `reserve`
    sectors of the `sectors` of the image are left."""
    offs = [_off_while_opening(unit, site, after_s) for after_s in AFTER_HELLO_S]
    for after_s in MORE_AFTER_HELLO_S:
        if max(off["held_ms"] for off in offs) >= MET_MS or sectors - received(unit) // SECTOR < reserve:
            break
        offs.append(_off_while_opening(unit, site, after_s))
    return offs


@pytest.mark.parametrize("layout", ["dual", "single"])
@pytest.mark.parametrize("streams,collecting", [(1, "writing"), (2, "opening")])
def test_scenario_off_heap_and_link_with_the_pages_of_others(images, layout, streams, collecting):
    """Three Offs while sectors are written and three or more while a connection opens (until one meets the computation
    of the signatures), each stored within 5000 ms, the first of all by the store that collects. The event streams are
    not those of the page that asks. The heap stays over its floor, a handshake with its box included, and the frames of
    the link keep their pace."""
    rng = random.Random(20270101)
    with _unit(images, layout, f"{layout}-{streams}") as unit, \
            ready_site(unit, images, WORKDIR, P384_ROOT) as site:
        pages = [_Stream(unit.port) for _ in range(streams)]
        try:
            assert post_json(unit, "/debug/cache-lines", {"lines": 0})[0] == 200
            assert post_json(unit, "/debug/stats-reset", {})[0] == 200
            site.range_s, mark = 0.15, len(_log(unit))
            thread, result = start(unit, "v1.2.0")
            wait_received(unit, 2 * SECTOR)
            assert wait_log(unit, HOLD_PROVEN, mark).group(3) == "proven, held"
            offs, sectors = {}, len(images["site"]["v1.2.0"]) // SECTOR
            reserve = OPENING_SECTORS + (WRITING_SECTORS if collecting == "opening" else 0)
            for moment in ("writing", "opening") if collecting == "writing" else ("opening", "writing"):
                offs[moment] = [_off_while_writing(unit, rng) for _ in range(3)] if moment == "writing" else \
                    _offs_while_opening(unit, site, sectors, reserve)
            figures = stats(unit)
            site.fails_from = 0
            thread.join(timeout=60)
            failed(result, 502, "download_failed", "http")
            update_over(unit)
            assert not [page.ended for page in pages if page.ended], "an event stream ended"
        finally:
            for page in pages:
                page.close()
        stack = main_stack_high_water(unit.log, after_ms=uptime_ms(unit), timeout_s=90)
        seen = {"off": offs, "rapi_gap_ms": figures["rapi"]["gap_worst_ms"], "heap_min": figures["heap"]["min_free"],
                "longest_computation_ms": figures["flash"]["core0_lag_worst_us"] // 1000, "main_stack": stack}
        FIGURES[f"{layout}, {streams} streams"] = seen
        print(json.dumps(seen, indent=1))
        assert offs[collecting][0]["collects"], "the first store did not collect"
        assert max(off["ms"] for moment in offs.values() for off in moment) <= OFF_STORED_MS
        first = offs["opening"][:len(AFTER_HELLO_S)]
        assert all(off["during"] for off in first), "an Off was given outside a handshake"
        assert max(off["held_ms"] for off in offs["opening"]) >= MET_MS, "no Off met the computation of the signatures"
        assert seen["rapi_gap_ms"] < RAPI_GAP_MS and "Link(Down)" not in _log(unit)[mark:]
        assert seen["heap_min"] >= MIN_FREE_FLOOR and stack <= STACK_BOUND


def test_scenario_hold_of_a_long_download(images):
    """A download of about 240 s, whose hold is still in force at the restart. What the hold lasts beside the download
    leaves room for one of 300 s, and for the 60 s that the restart may wait for pending writes (design D4b)."""
    with _unit(images, "dual", "long") as unit, ready_site(unit, images, WORKDIR) as site:
        site.range_s, boot, mark = 0.5, banners(unit), len(_log(unit))
        start(unit, "v1.2.0")
        wait_until(lambda: banners(unit) > boot, timeout_s=400, what="the restart")
        text = _log(unit)[mark:]
    held = next(int(m[1]) for m in GATES_EVENT.finditer(text) if int(m[2]) & UPDATE_GATE_BIT)
    began, switch, restart = (times(text, what)[0] - held for what in (
        "mqtt: yielded$", r"ota: upload \d+: switched", "restart: configuration settled"))
    FIGURES["age_of_the_hold_ms"] = {"download": began, "switch": switch, "restart": restart}
    print(FIGURES["age_of_the_hold_ms"])
    assert 190_000 < switch < DOWNLOAD_MAX_MS
    assert began + DOWNLOAD_MAX_MS + (restart - switch) + RESTART_WAITS_MS < HOLD_MAX_MS
