"""L2: the version that the charger downloads itself (change `m6-github-update`, tasks 3.3, 4.1 and 4.3; spec
`published-updates`). esp-emu esp32s3 only, the `test` images A and B of test_ota.py, the site of `download_support` on
the host.

The tests run in order on one unit without a controller. The first ones switch nothing. The last ones install five
versions, so the unit changes slot each time: two stable versions, a beta, a development version, and an older one over
it. The other failures are in `test_download_restart.py`, `test_download_site.py` and `test_download_network.py`, the
charge in `test_download_hold.py`.

L2 evidence only. Switched on by NOVA_L2_HTTP=1, NOVA_L2_MQTT=1 and NOVA_L2_SNTP=1. Logs in `artifacts/download/`.
"""
import time

import pytest

from download_support import (OFF_STORED_S, OPENS, RUNS, accepts_an_update, after_mqtt, download, download_unit, failed,
                              free_heap, given_back, images_of_the_site, published, ready_site, start, update_over,
                              wait_received)
from mqtt_support import CLIENT_ID, MEASUREMENTS, MQTT, STACK_BOUND, main_stack_high_water
from nvs_support import SECTOR
from ota_chain import ARTIFACTS, USER_STORED, post_json, state_doc, uptime_ms, wait_confirmed_boot
from test_http import http_request, wait_until
from test_ota import BANNER, _auth, _erases, _log, _otadata

pytestmark = RUNS
WORKDIR = ARTIFACTS / "download"


@pytest.fixture(scope="module")
def images():
    return images_of_the_site()


@pytest.fixture(scope="module")
def unit(images):
    with download_unit(images["a_merged"], WORKDIR) as emu:
        yield emu


@pytest.fixture
def site(unit, images):
    with ready_site(unit, images, WORKDIR) as site:
        yield site


@pytest.mark.parametrize("asked, sent", [
    ("v1.3.0", "v1.2.0"), ("v1.3.0-beta.2", "v1.3.0"), ("v1.3.0", "v1.3.0-beta.2"),
], ids=["another", "stable_for_its_beta", "beta_for_its_stable"])
def test_scenario_another_version_in_the_file(unit, site, images, asked, sent):
    """The file has another version than the one asked for, the whole of which may begin it or the other way round: 422
    `invalid_image`, reason `version`, after one range, with nothing erased."""
    free, erases, otadata = free_heap(unit), _erases(unit), _otadata(unit, WORKDIR)
    site.images = {asked: published(images["site"]["v1.2.0"], sent)}
    status, doc = download(unit, asked)
    failed({"status": status, "doc": doc}, 422, "invalid_image", "version")
    assert site.ranges == [(0, 1)]
    assert _erases(unit) == erases and _otadata(unit, WORKDIR) == otadata
    update_over(unit)
    given_back(unit, free)


def test_scenario_off_during_a_download(unit, site):
    """An Off sent in the middle of a download is stored while it goes on, and the stack keeps its margin. The
    site then fails: 502 `download_failed`, reason `http`, nothing is switched, and the charger is still off."""
    free, otadata, boots = free_heap(unit), _otadata(unit, WORKDIR), _log(unit).count(BANNER)
    site.range_s = 0.1
    thread, result = start(unit, "v1.2.0")
    wait_received(unit, 60 * SECTOR)
    stored = len(USER_STORED.findall(_log(unit)))
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "off"})[0] == 200
    asked = len(site.ranges)
    wait_until(lambda: len(USER_STORED.findall(_log(unit))) > stored, timeout_s=OFF_STORED_S, step_s=0.1,
               what="the Off stored")
    print(f"Off: stored while the site answered {len(site.ranges) - asked} ranges")
    wait_received(unit, 120 * SECTOR)
    site.fails_from = 0
    thread.join(timeout=60)
    failed(result, 502, "download_failed", "http")
    update_over(unit)
    assert state_doc(unit)["mode"] == "off"
    assert _otadata(unit, WORKDIR) == otadata and _log(unit).count(BANNER) == boots
    stack = main_stack_high_water(unit.log, after_ms=uptime_ms(unit), timeout_s=90)
    print(f"main stack after two downloads: {stack} B")
    assert stack <= STACK_BOUND
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
    given_back(unit, free)


def test_scenario_no_memory_for_another_connection(unit, site):
    """Once the connection is cut, the heap has no room for another handshake: three openings, then 503 `busy`, and
    what the download held is free."""
    free, otadata = free_heap(unit), _otadata(unit, WORKDIR)
    site.range_s = 0.1
    thread, result = start(unit, "v1.2.0")
    wait_received(unit, 30 * SECTOR)
    # About 11,000 B more once this request is over, up to 14,400 if a transfer holds some at that moment: still less
    # than the 32,768 B that a handshake must leave.
    status, _, held = post_json(unit, "/debug/heap-leave", {"bytes": 17_000, "ms": 20_000})
    assert status == 200, (status, held)
    before = len(site.connections)
    site.cuts = [(len(site.ranges) + 5) * SECTOR]
    thread.join(timeout=60)
    failed(result, 503, "busy")
    assert len(site.connections) == before + 3 and site.ranges[-1][1] == before
    wait_until(lambda: post_json(unit, "/debug/heap-leave", {"bytes": 0})[0] == 200, timeout_s=40,
               what="the heap released")
    update_over(unit)
    assert _otadata(unit, WORKDIR) == otadata
    given_back(unit, free)


def _installed(unit, images, version: str, before: int, status: int, doc: dict) -> None:
    """The answer of the switch, then the new image on trial, and kept."""
    assert status == 202, doc
    assert doc["version"] == f"0.0.0+{version}" and doc["foreign"] is False, doc
    wait_confirmed_boot(unit, before, images["build"][version])


def test_scenario_a_published_version_is_installed(unit, site, images):
    """The whole of v1.2.0, range after range on one connection, which opens once the broker has lost the unit: 202, the
    restart, and the new image is kept."""
    free_heap(unit)  # MQTT is connected
    boots, mark = _log(unit).count(BANNER), len(_log(unit))
    status, doc = download(unit, "v1.2.0")
    opened = site.connections[0]["at"] + time.time() - time.monotonic()
    gone = max(at for at, _ in unit.broker.log_lines(f"Client {CLIENT_ID} "))
    print(f"MQTT's session ended {opened - gone:.3f} s before the connection to the site")
    assert gone <= opened and after_mqtt(_log(unit)[mark:], OPENS) >= 0
    _installed(unit, images, "v1.2.0", boots, status, doc)
    size = len(images["site"]["v1.2.0"])
    assert site.ranges == [(first, 1) for first in range(0, size, SECTOR)]


def test_scenario_a_cut_is_resumed(unit, site, images):
    """The connection is cut in the middle of a range: another one asks for the same range, no byte is asked for
    twice beside it, and the version is installed. The site is slow: the page's request gets its answer after more
    than 60 s of silence, longer than the 45 s after which the unit drops a client that is gone."""
    free, boots, cut = free_heap(unit), _log(unit).count(BANNER), 100 * SECTOR + 1000
    site.cuts, site.range_s = [cut], 0.1
    started = time.monotonic()
    status, doc = download(unit, "v1.2.1")
    assert time.monotonic() - started > 60
    _installed(unit, images, "v1.2.1", boots, status, doc)
    size, again = len(images["site"]["v1.2.1"]), 100 * SECTOR
    assert site.ranges == [(first, 1) for first in range(0, again + 1, SECTOR)] \
        + [(first, 2) for first in range(again, size, SECTOR)]
    given_back(unit, free)


def _settings(unit) -> dict:
    """What an update must keep, as a page with a session reads it. The state of the connection is not a setting."""
    session = _auth(unit)
    docs = {}
    for path in (MQTT, MEASUREMENTS, "/api/v1/installer/limits", "/api/v1/installer/host-names", "/api/v1/schedule"):
        status, _, doc = http_request(unit.port, "GET", path, headers=session, timeout=20)
        assert status == 200, (path, status, doc)
        docs[path] = {name: value for name, value in doc.items() if name not in ("status", "mqtt_state", "readings")}
    return {**docs, "mode": state_doc(unit)["mode"]}


def test_scenario_beta_then_development_then_an_older_version(unit, site, images):
    """`v1.3.0-beta.2`, the development version `1a2b3c4`, which has no number, then `v1.2.0`, lower than the beta: each
    is downloaded, starts and is kept, with the settings of the unit. Nova compares no number (design D1c)."""
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "off"})[0] == 200
    kept = _settings(unit)
    assert kept["mode"] == "off" and kept[MQTT]["enabled"] is True, kept
    for version in ("v1.3.0-beta.2", "1a2b3c4", "v1.2.0"):
        boots = _log(unit).count(BANNER)
        status, doc = download(unit, version)
        _installed(unit, images, version, boots, status, doc)
        assert _settings(unit) == kept
        accepts_an_update(unit, site)  # the address of the test site is lost at each restart
