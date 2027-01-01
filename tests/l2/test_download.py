"""L2: the version that the charger downloads itself (change `m6-github-update`, tasks 3.3 and 4.1; spec
`published-updates`). esp-emu esp32s3 only, the `test` images A and B of test_ota.py, the site of `download_support` on
the host.

One unit without a controller, as in test_ota.py, with a time server (no certificate is checked without the time) and
an MQTT broker, whose connection gives its memory up for each download. The tests run in order on it. The first ones
switch nothing. The last two install a version each, so the unit ends on the other slot twice.

Its own first proof: the rest of the failure modes comes with group 4 of the change.

L2 evidence only. Switched on by NOVA_L2_HTTP=1, NOVA_L2_MQTT=1 and NOVA_L2_SNTP=1. Logs in `artifacts/download/`.
"""
import os
import threading
import time

import pytest

from download_support import UpdateSite, build_of, download, published, use_site
from mqtt_support import STACK_BOUND, Broker, main_stack_high_water, nvs_args, wait_state
from nvs_support import SECTOR, copy_with_nvs, nova_nvs_image
from ota_chain import ARTIFACTS, USER_STORED, post_json, state_doc, stats, uptime_ms, wait_confirmed_boot
from sntp_server import SntpServer
from test_http import HOSTNAME, STATION, Emu, _info_ok, wait_until
from test_ota import BANNER, OTA_0, PUBLISHED, _erases, _image, _image_len, _log, _otadata
from tls_support import GATEWAY

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_SNTP") != "1", reason="NOVA_L2_SNTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CHIP", "esp32s3") != "esp32s3", reason="esp32s3 only: the station"),
]
WORKDIR = ARTIFACTS / "download"
HEAP_NOISE = 512  # of `test_tls_client.py`; the smallest block of a download is over three times this
OFF_STORED_S = 5  # `firmware-update`, "Off during a held update with a starved cache"


@pytest.fixture(scope="module")
def images():
    """Image A (merged, the unit starts on it), and what the site publishes."""
    merged = _image("NOVA_L2_OTA_A", "nova-test-esp32s3-a.merged.bin")
    b = _image("NOVA_L2_OTA_B", "nova-test-esp32s3-b.bin").read_bytes()
    a = merged.read_bytes()[OTA_0:]
    a = a[:_image_len(a)]
    site = {
        "v1.2.0": published(b, "v1.2.0"),
        "v1.2.1": published(a, "v1.2.1"),
        # The file of another version under this address.
        "v1.3.0": published(b, "v1.2.0"),
    }
    # The build that `info` gives is compiled in: it stays that of the image, whatever its descriptor says.
    return {"a_merged": merged, "site": site, "build": {"v1.2.0": build_of(b), "v1.2.1": build_of(a)}}


@pytest.fixture(scope="module")
def unit(images):
    WORKDIR.mkdir(parents=True, exist_ok=True)
    with Broker() as broker, SntpServer(int(os.environ.get("NOVA_L2_SNTP_PORT", "12123")), ["good"]):
        mqtt, secrets = nvs_args(broker)
        nvs = nova_nvs_image(WORKDIR, "unit", ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", GATEWAY,
                                               *mqtt], secrets=secrets)
        flash = copy_with_nvs(images["a_merged"], WORKDIR, "unit", nvs)
        emu = Emu("esp32s3", flash, WORKDIR / "unit.log", timeout_s=3600, control=True)
        try:
            wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=120, what="HTTP on the station address")
            wait_until(lambda: PUBLISHED in _log(emu), timeout_s=30, what="the published OTA state")
            yield emu
        finally:
            emu.stop()


@pytest.fixture
def site(unit, images):
    """The site, freshly set, and a unit that knows the time and runs no update."""
    with UpdateSite(images["site"], WORKDIR / "certs") as site:
        wait_until(lambda: state_doc(unit)["clock"]["state"] == "synced", timeout_s=90, what="the time known")
        use_site(unit, site)
        yield site
        assert not site.wrong, site.wrong


def _free_heap(unit) -> int:
    """The level with MQTT connected, its session included: the highest of 2 s, as a request that ends holds 2 KB."""
    wait_state({"port": unit.port, "auth": {}}, "connected", 90)
    levels = []
    for _ in range(5):
        levels.append(stats(unit)["heap"]["free"])
        time.sleep(0.4)
    return max(levels)


def _given_back(unit, free: int) -> None:
    """MQTT is connected again and the heap is at its level from before the download."""
    after = _free_heap(unit)
    print(f"free heap: {free} B before, {after} B after")
    assert after >= free - HEAP_NOISE


def _start(unit, version: str) -> tuple[threading.Thread, dict]:
    result: dict = {}

    def run():
        result["status"], result["doc"] = download(unit, version)

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    return thread, result


def _received(unit, at_least: int) -> None:
    wait_until(lambda: (state_doc(unit)["firmware_update"] or {}).get("received_bytes", 0) >= at_least,
               timeout_s=120, step_s=0.25, what=f"{at_least} B received")


def _update_over(unit) -> None:
    """The hold is released and no progress is shown."""
    wait_until(lambda: "firmware_update" not in state_doc(unit)["closed_gates"], timeout_s=20, what="the hold released")
    assert state_doc(unit)["firmware_update"] is None


def test_scenario_another_version_in_the_file(unit, site):
    """The file has the version v1.2.0 where v1.3.0 was asked for: 422 `invalid_image`, reason `version`, after one
    range, with nothing erased."""
    free, erases, otadata = _free_heap(unit), _erases(unit), _otadata(unit, WORKDIR)
    status, doc = download(unit, "v1.3.0")
    assert (status, doc["error"]["code"], doc["error"]["reason"]) == (422, "invalid_image", "version"), doc
    assert site.ranges == [(0, 1)]
    assert _erases(unit) == erases and _otadata(unit, WORKDIR) == otadata
    _update_over(unit)
    _given_back(unit, free)


def test_scenario_off_during_a_download(unit, site):
    """An Off sent in the middle of a download is stored while it goes on, and the stack keeps its margin. The
    site then fails: 502 `download_failed`, reason `http`, nothing is switched, and the charger is still off."""
    free, otadata, boots = _free_heap(unit), _otadata(unit, WORKDIR), _log(unit).count(BANNER)
    site.range_s = 0.1
    thread, result = _start(unit, "v1.2.0")
    _received(unit, 60 * SECTOR)
    stored = len(USER_STORED.findall(_log(unit)))
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "off"})[0] == 200
    asked = len(site.ranges)
    wait_until(lambda: len(USER_STORED.findall(_log(unit))) > stored, timeout_s=OFF_STORED_S, step_s=0.1,
               what="the Off stored")
    print(f"Off: stored while the site answered {len(site.ranges) - asked} ranges")
    _received(unit, 120 * SECTOR)
    site.fails_from = 0
    thread.join(timeout=60)
    assert result["status"] == 502 and result["doc"]["error"]["reason"] == "http", result
    _update_over(unit)
    assert state_doc(unit)["mode"] == "off"
    assert _otadata(unit, WORKDIR) == otadata and _log(unit).count(BANNER) == boots
    stack = main_stack_high_water(unit.log, after_ms=uptime_ms(unit), timeout_s=90)
    print(f"main stack after two downloads: {stack} B")
    assert stack <= STACK_BOUND
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
    _given_back(unit, free)


def test_scenario_no_memory_for_another_connection(unit, site):
    """Once the connection is cut, the heap has no room for another handshake: three openings, then 503 `busy`, and
    what the download held is free."""
    free, otadata = _free_heap(unit), _otadata(unit, WORKDIR)
    site.range_s = 0.1
    thread, result = _start(unit, "v1.2.0")
    _received(unit, 30 * SECTOR)
    # About 11,000 B more once this request is over: less than the 32,768 B that a handshake must leave.
    status, _, held = post_json(unit, "/debug/heap-leave", {"bytes": 20_000, "ms": 20_000})
    assert status == 200, (status, held)
    before = len(site.connections)
    site.cuts = [(len(site.ranges) + 5) * SECTOR]
    thread.join(timeout=60)
    assert result["status"] == 503 and result["doc"]["error"]["code"] == "busy", result
    assert len(site.connections) == before + 3 and site.ranges[-1][1] == before
    wait_until(lambda: post_json(unit, "/debug/heap-leave", {"bytes": 0})[0] == 200, timeout_s=40,
               what="the heap released")
    _update_over(unit)
    assert _otadata(unit, WORKDIR) == otadata
    _given_back(unit, free)


def _installed(unit, images, version: str, before: int, status: int, doc: dict) -> None:
    """The answer of the switch, then the new image on trial, and kept."""
    assert status == 202, doc
    assert doc["version"] == f"0.0.0+{version}" and doc["foreign"] is False, doc
    wait_confirmed_boot(unit, before, images["build"][version])


def test_scenario_a_published_version_is_installed(unit, site, images):
    """The whole of v1.2.0, range after range on one connection: 202, the restart, and the new image is kept."""
    boots = _log(unit).count(BANNER)
    status, doc = download(unit, "v1.2.0")
    _installed(unit, images, "v1.2.0", boots, status, doc)
    size = len(images["site"]["v1.2.0"])
    assert site.ranges == [(first, 1) for first in range(0, size, SECTOR)]


def test_scenario_a_cut_is_resumed(unit, site, images):
    """The connection is cut in the middle of a range: another one asks for the same range, no byte is asked for
    twice beside it, and the version is installed. The site is slow: the page's request gets its answer after more
    than 60 s of silence, longer than the 45 s after which the unit drops a client that is gone."""
    free, boots, cut = _free_heap(unit), _log(unit).count(BANNER), 100 * SECTOR + 1000
    site.cuts, site.range_s = [cut], 0.1
    started = time.monotonic()
    status, doc = download(unit, "v1.2.1")
    assert time.monotonic() - started > 60
    _installed(unit, images, "v1.2.1", boots, status, doc)
    size, again = len(images["site"]["v1.2.1"]), 100 * SECTOR
    assert site.ranges == [(first, 1) for first in range(0, again + 1, SECTOR)] \
        + [(first, 2) for first in range(again, size, SECTOR)]
    _given_back(unit, free)
