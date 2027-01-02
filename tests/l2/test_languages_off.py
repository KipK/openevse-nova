"""L2: an Off during a language download, and what the charger has left beside the pages of others (change
`m6-language-packs`, task 6.2; spec `language-packs` "A language never holds up the charger"). A charging unit on the
chain of `test_reset.chain_unit` without MQTT, whose next store of the settings collects garbage; the site of
`download_support`. Two cores, then the single-core image for the Off alone.

Timed: nothing else should run beside. L2 evidence only. Needs NOVA_L2_HTTP=1, NOVA_L2_SNTP=1, NOVA_L2_CONTROL=1 and
NOVA_L2_AUGMENT=1, esp32s3 only. Logs and `figures.json` in `artifacts/languages-off/`.
"""
import http.client
import json
import os
import re
import shutil
import socket
import time
from pathlib import Path

import pytest

from download_support import RUNS as DOWNLOADS
from download_support import SNTP_PORT
from mqtt_support import STACK_BOUND, main_stack_high_water
from ota_chain import (ARTIFACTS, USER_STORED, ChainEmu, post_json, sim_post, state_doc, stats, uptime_ms,
                       wait_charging, wait_lock_released, wait_status)
from ota_store import AGED, MIN_FREE_FLOOR
from sntp_server import SntpServer
from test_flash_churn import stores
from test_http import STATION, wait_until
from test_languages import PACKS, added, ask, image_a, in_thread, kept, pack, packs_of
from test_mqtt_off_store import _Stream
from test_ota import _log
from test_reset import chain_unit
from tls_support import GATEWAY

pytestmark = [*(mark for mark in DOWNLOADS if "NOVA_L2_MQTT" not in str(mark.kwargs)),
              *(pytest.mark.skipif(os.environ.get(name) != "1", reason=f"{name} not set")
                for name in ("NOVA_L2_CONTROL", "NOVA_L2_AUGMENT"))]
WORKDIR = ARTIFACTS / "languages-off"
OFF_STORED_MS = 2000
RAPI_GAP_MS = 2000  # the time the link gives a reply, well under the heartbeat supervision
STAMPED = re.compile(r"^\s*(\d+) (?:INFO|WARN)\s", re.M)
BIG = pack(5, 25_500)  # about 28,000 B of the 28,608 that a place holds
FIGURES: dict = {}


@pytest.fixture(scope="module", autouse=True)
def figures():
    shutil.rmtree(WORKDIR, ignore_errors=True)
    WORKDIR.mkdir(parents=True)
    yield
    (WORKDIR / "figures.json").write_text(json.dumps(FIGURES, indent=1) + "\n")


def _mode(unit, mode: str, since: int | None = None) -> dict:
    """The command and its store. `ms`: from before the command to the stored record, so never too low. A Normal is
    written at most every 10 s; an Off at once."""
    since = uptime_ms(unit) if since is None else since
    mark, sent = len(_log(unit)), time.monotonic()
    assert post_json(unit, "/api/v1/commands/mode", {"mode": mode}, timeout=30)[0] == 200
    answered_ms = int((time.monotonic() - sent) * 1000)
    wait_until(lambda: USER_STORED.search(_log(unit)[mark:]), timeout_s=30, step_s=0.05, what="the store")
    text = _log(unit)[mark:]
    store = next(s for s in stores(text) if s["key"] == "User")
    return {"ms": int(USER_STORED.search(text)[1]) - since, "answered_ms": answered_ms,
            "collects": store["erases"] == 1}


def _off_at(unit, site, asked: int) -> dict:
    """A download during a charge, and an Off as the site answers the range number `asked`: what follows it is the
    flash calls of that range, the last one's being the read back and the description."""
    sim_post(unit, "/api/ev/request_charge")
    wait_charging(unit)
    assert post_json(unit, "/debug/stats-reset", {})[0] == 200
    site.range_s, first, mark = 1.0, len(site.ranges), len(_log(unit))
    thread, result = in_thread(lambda: ask(unit, "PUT", "de"))
    wait_until(lambda: len(site.ranges) >= first + asked, timeout_s=30, step_s=0.02, what=f"range {asked}")
    time.sleep(site.range_s)
    off = _mode(unit, "off")
    thread.join(timeout=60)
    added(result[0])
    wait_status(unit, ("paused", "disconnected"), "the charge stopped")
    rapi = stats(unit)["rapi"]["gap_worst_ms"]
    _mode(unit, "normal")
    seen = {"at_range": asked, "of": len(site.ranges) - first, "off_ms": off["ms"], "collects": off["collects"],
            "rapi_gap_ms": rapi}
    print(seen)
    assert off["ms"] <= OFF_STORED_MS and rapi < RAPI_GAP_MS and "Link(Down)" not in _log(unit)[mark:], seen
    return seen


def _slow_reader(port: int) -> dict:
    """Takes `fr` 1,024 B every 0.4 s into a small buffer, about 11 s in all: the status, whether all of it came, after
    how long, and what cut it."""
    sock = socket.socket()
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 2048)
    sock.settimeout(40)
    got, cut, started = b"", None, time.monotonic()
    with sock:
        try:
            sock.connect(("127.0.0.1", port))
            sock.sendall(f"GET /api/v1/languages/fr HTTP/1.1\r\nHost: {STATION}\r\nConnection: close\r\n\r\n".encode())
            while piece := sock.recv(1024):
                got += piece
                time.sleep(0.4)
        except OSError as e:
            cut = type(e).__name__
    head, _, body = got.partition(b"\r\n\r\n")
    return {"status": head[9:12].decode(), "whole": body == BIG, "bytes": len(body), "cut": cut,
            "s": round(time.monotonic() - started, 1)}


def _all_at_once(unit, site) -> dict:
    """A download, two event streams and four slow readers at once, then an Off during the charge. The download is asked
    for first: on this chip, with the pages already there, the memory for it is short of a few KB at times and the
    answer is `busy`. The seven connections of the station are then all taken, so the Off is sent again until one of
    them is free (`off_waited_ms`), like any request; from there on it has its usual bound (`off_ms`)."""
    sim_post(unit, "/api/ev/request_charge")
    wait_charging(unit)
    assert post_json(unit, "/debug/stats-reset", {})[0] == 200
    site.range_s, ranges = 1.5, len(site.ranges)
    thread, result = in_thread(lambda: ask(unit, "PUT", "es"))
    wait_until(lambda: len(site.ranges) > ranges, timeout_s=30, step_s=0.02, what="the first range")
    time.sleep(1)  # the connections of the requests above are free again
    pages = [_Stream(unit.port) for _ in range(2)]
    try:
        readers = [in_thread(lambda: _slow_reader(unit.port)) for _ in range(4)]
        time.sleep(1)
        reading = sum(reader.is_alive() for reader, _ in readers)
        downloading = thread.is_alive()
        first, refused = time.monotonic(), 0
        while True:
            # The last time the unit wrote: before the command, so the figure is never too low, by up to about 1 s.
            since, sent = int(STAMPED.findall(_log(unit))[-1]), time.monotonic()
            try:
                off = _mode(unit, "off", since=since)
                break
            except (OSError, http.client.HTTPException):
                refused += 1
                assert sent - first < 30, "no connection for the Off in 30 s"
                time.sleep(0.2)
        waited_ms = int((sent - first) * 1000)
        thread.join(timeout=60)
        for reader, _ in readers:
            reader.join(timeout=60)
        figures = stats(unit)
        level = min(stats(unit)["heap"]["free"] for _ in range(3))  # two event streams, at rest again
        assert not [page.ended for page in pages if page.ended], "an event stream ended"
    finally:
        for page in pages:
            page.close()
    added(result[0])
    got = [outcome[0] for _, outcome in readers]
    stack = main_stack_high_water(unit.log, after_ms=uptime_ms(unit), timeout_s=90)
    seen = {"readers_still_reading_at_the_off": reading, "downloading_at_the_off": downloading, "off_ms": off["ms"],
            "off_answered_ms": off["answered_ms"], "off_refused": refused, "off_waited_ms": waited_ms,
            "free_with_two_streams": level,
            "heap_min": figures["heap"]["min_free"], "rapi_gap_ms": figures["rapi"]["gap_worst_ms"],
            "main_stack": stack, "readers": got}
    print(seen)
    assert all(reader["status"] == "200" and reader["whole"] for reader in got), seen
    assert off["ms"] <= OFF_STORED_MS and seen["rapi_gap_ms"] < RAPI_GAP_MS, seen
    assert seen["heap_min"] >= MIN_FREE_FLOOR and stack <= STACK_BOUND, seen
    return seen


@pytest.mark.parametrize("layout,moments", [("dual", (1, 4, 7)), ("single", (1, 7))])
def test_scenario_off_during_a_download_without_mqtt(layout, moments):
    """Without MQTT a language is added during a charge. An Off at several moments of a download, the first by the store
    that collects, is stored within 2000 ms, and the frames of the link keep their pace. On two cores, then four slow
    readers, two event streams and a download at once."""
    merged = image_a() if layout == "dual" else Path(os.environ["NOVA_L2_SINGLE_IMAGE"])
    with SntpServer(SNTP_PORT, ["good"]), \
            chain_unit(merged, WORKDIR / layout, emu_timeout="900s", nvs_args=("--sntp-server", GATEWAY, *AGED)) as raw:
        unit = ChainEmu(raw)
        wait_lock_released(unit)
        wait_charging(unit)
        with packs_of(unit) as site:
            wait_until(lambda: kept(unit) == [], timeout_s=30, what="the packs read, none kept")
            if layout == "dual":
                site.images = {**PACKS, "fr": BIG}
                added(ask(unit, "PUT", "fr"))
                assert state_doc(unit)["status"]["kind"] == "charging"
            seen = {"offs": [_off_at(unit, site, asked) for asked in moments]}
            assert seen["offs"][0]["collects"], "the first store did not collect"
            if layout == "dual":
                seen["all at once"] = _all_at_once(unit, site)
        FIGURES[layout] = seen
