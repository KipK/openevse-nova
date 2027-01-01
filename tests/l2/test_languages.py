"""L2: the language packs (change `m6-language-packs`, tasks 3.2 to 3.4; spec `language-packs`): a language is added from
the site, read by two pages at once during another download, removed while it is read, lost in the middle of a download,
and kept across a restart. Then each end of a download: an allocation refused, the access point, a restart, a factory
reset, a charge. The site is that of `download_support`, the unit that of `test_download.py`, without a controller and
with MQTT connected; the charge has a unit of its own on the chain of `test_reset.chain_unit`.

The tests run in order on one unit, and each leaves what the next one starts from: 10 additions at most are admitted
between two restarts. L2 evidence only. Switched on by NOVA_L2_HTTP=1, NOVA_L2_MQTT=1 and NOVA_L2_SNTP=1; the charge needs
NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1 too. Logs in `artifacts/languages/`.
"""
import contextlib
import gzip
import http.client
import json
import os
import random
import re
import socket
import threading
import time

import pytest

from download_support import (OPENS, RANGE, RUNS, SNTP_PORT, UpdateSite, after_mqtt, download_unit, failed, free_heap,
                              given_back, times, use_site)
from mqtt_support import STACK_BOUND, Broker, main_stack_high_water, nvs_args, wait_state
from nvs_support import SECTOR
from ota_chain import (ARTIFACTS, BANNER, ChainEmu, after_last_banner, banners, post_json, sim_post, state_doc, stats, uptime_ms,
                       wait_confirmed, wait_log, wait_status)
from sntp_server import SntpServer
from test_http import STATION, http_request, wait_until
from test_network import CUSTOM_AP_PSK
from test_ota import _auth, _image, _log
from test_reset import CONFIRMED, FRESH, RESET, chain_unit
from tls_support import GATEWAY

pytestmark = RUNS
WORKDIR = ARTIFACTS / "languages"
PATH = "/api/v1/languages/"


def pack(seed: int, size: int) -> bytes:
    """Texts that compress to about `size` bytes."""
    some = random.Random(seed)
    texts = {f"key.{n}": some.randbytes(60).hex() for n in range(size // 68)}
    return gzip.compress(json.dumps(texts).encode(), mtime=0)


PACKS = {"fr": pack(1, 20_000), "de": pack(2, 24_000), "es": pack(3, 20_000)}


class PackSite(UpdateSite):
    """A test image has no version: its packs are those of `main`."""
    request = re.compile(rb"GET /openevse-nova/lang/main/([a-z]{2})\.json\.gz" + RANGE)


def image_a():
    return _image("NOVA_L2_OTA_A", "nova-test-esp32s3-a.merged.bin")


@pytest.fixture(scope="module")
def unit():
    # With this password the station of the emulator does not join the unit's own access point.
    with download_unit(image_a(), WORKDIR, secrets={"ap_psk": CUSTOM_AP_PSK}) as emu:
        yield emu


@contextlib.contextmanager
def packs_of(emu):
    with PackSite(PACKS, WORKDIR / "certs") as site:
        wait_confirmed(emu)
        wait_until(lambda: state_doc(emu)["clock"]["state"] == "synced", timeout_s=90, what="the time known")
        use_site(emu, site)
        yield site
        assert not site.wrong, site.wrong


@pytest.fixture
def site(unit):
    with packs_of(unit) as site:
        yield site


def info(emu) -> dict:
    status, _, doc = http_request(emu.port, "GET", "/api/v1/info")
    assert status == 200, (status, doc)
    return doc


def kept(emu) -> list[str] | None:
    """The codes of `info.languages`, each stored by this image; None while the packs are not read."""
    doc = info(emu)
    if "languages" not in doc:
        return None
    assert all(language["version"] == doc["build"] for language in doc["languages"]), doc
    return sorted(language["code"] for language in doc["languages"])


def ask(emu, method: str, code: str) -> dict:
    status, _, doc = http_request(emu.port, method, PATH + code, timeout=60)
    print(f"{method} {code}: {status} {doc}")
    return {"status": status, "doc": doc}


def added(result: dict) -> None:
    assert result == {"status": 200, "doc": {}}


def read(emu, code: str, known: str | None = None, midway=None) -> tuple[int, dict, bytes]:
    """As a browser: the answer and its bytes, up to the end or the reset. `midway` is called once the first bytes are
    there."""
    connection = http.client.HTTPConnection("127.0.0.1", emu.port, timeout=30)
    try:
        connection.request("GET", PATH + code, headers={"Host": STATION, **({"If-None-Match": known} if known else {})})
        answer = connection.getresponse()
        body = answer.read(1)
        if midway:
            midway()
        try:
            while piece := answer.read1(512):
                body += piece
        except ConnectionResetError:
            print(f"{code}: reset after {len(body)} B")
        return answer.status, dict(answer.getheaders()), body
    finally:
        connection.close()


def has(emu, code: str) -> dict:
    """The pack is read whole, byte for byte. Its headers."""
    status, headers, body = read(emu, code)
    assert status == 200 and body == PACKS[code], (status, len(body))
    return headers


def in_thread(run) -> tuple[threading.Thread, list]:
    results: list = []
    thread = threading.Thread(target=lambda: results.append(run()), daemon=True)
    thread.start()
    return thread, results


def test_scenario_a_language_is_added_and_read(unit, site):
    """Nothing is kept at first: an empty list, and 404. The pack comes range after range once MQTT has left, and is
    listed and read as it was sent. A page that knows it gets 304."""
    wait_until(lambda: kept(unit) == [], timeout_s=30, what="the packs read, none kept")
    assert ask(unit, "GET", "fr")["status"] == 404
    free, mark = free_heap(unit), len(_log(unit))
    added(ask(unit, "PUT", "fr"))
    assert kept(unit) == ["fr"]
    assert site.ranges == [(first, 1) for first in range(0, len(PACKS["fr"]), SECTOR)]
    assert after_mqtt(_log(unit)[mark:], OPENS) >= 0
    headers = has(unit, "fr")
    assert (headers["Content-Type"], headers["Content-Encoding"], headers["Cache-Control"]) \
        == ("application/json", "gzip", "no-cache"), headers
    status, _, body = read(unit, "fr", known=headers["ETag"])
    assert (status, body) == (304, b"")
    given_back(unit, free)


def test_scenario_two_pages_during_a_download(unit, site):
    """Two pages read a language in a loop while another one is downloaded: each answer is the whole pack asked for. The
    lowest heap and the stack are noted."""
    free, site.range_s = free_heap(unit), 0.5
    post_json(unit, "/debug/stats-reset", {})
    thread, results = in_thread(lambda: ask(unit, "PUT", "de"))
    wait_until(lambda: site.ranges, timeout_s=30, step_s=0.05, what="the first range")

    def page() -> int:
        reads = 0
        while thread.is_alive():
            has(unit, "fr")
            reads += 1
        return reads

    pages = [in_thread(page) for _ in range(2)]
    thread.join(timeout=60)
    for reader, reads in pages:
        reader.join(timeout=30)
        assert reads and reads[0] >= 1, "a page failed"
    added(results[0])
    print(f"reads during the download: {[reads[0] for _, reads in pages]}, lowest heap {stats(unit)['heap']['min_free']} B")
    assert kept(unit) == ["de", "fr"]
    has(unit, "de")
    stack = main_stack_high_water(unit.log, after_ms=uptime_ms(unit), timeout_s=90)
    print(f"main stack: {stack} B")
    assert stack <= STACK_BOUND
    given_back(unit, free)


def test_scenario_removed_while_a_page_reads_it(unit, site):
    """The connection is cut before the announced length, with nothing but bytes of the pack before. The removal does not
    touch MQTT, and can be asked again."""
    results, sessions = [], len(unit.broker.connections())
    status, headers, got = read(unit, "de", midway=lambda: results.append(ask(unit, "DELETE", "de")))
    assert results == [{"status": 204, "doc": None}]
    assert status == 200 and int(headers["Content-Length"]) == len(PACKS["de"]) > len(got), len(got)
    assert PACKS["de"].startswith(got)
    assert kept(unit) == ["fr"] and ask(unit, "GET", "de")["status"] == 404
    assert ask(unit, "DELETE", "de")["status"] == 204
    assert not site.ranges and len(unit.broker.connections()) == sessions
    has(unit, "fr")


def test_scenario_cut_in_the_middle_of_a_download(unit, site):
    """The connection to the site is lost in the third range: 502 `tcp`, one try, what was kept stays, and the heap and
    MQTT come back. The same language is then added."""
    free, site.cuts = free_heap(unit), [2 * SECTOR + 100]
    failed(ask(unit, "PUT", "es"), 502, "download_failed", "tcp")
    assert len(site.connections) == 1 and len(site.ranges) == 3
    assert kept(unit) == ["fr"]
    given_back(unit, free)
    added(ask(unit, "PUT", "es"))
    assert kept(unit) == ["es", "fr"]


def test_scenario_kept_across_a_restart(unit):
    """After a restart the packs are read while the charger runs: after its first command to the controller, with nothing
    erased, and they are all there."""
    boot = banners(unit)
    status, _, doc = post_json(unit, "/api/v1/installer/restart", {}, headers=_auth(unit))
    assert status == 202, (status, doc)
    wait_until(lambda: banners(unit) > boot, timeout_s=60, what="the restart")
    wait_until(lambda: kept(unit) is not None, timeout_s=60, step_s=0.2, what="the packs read")
    assert kept(unit) == ["es", "fr"]
    assert info(unit)["flash_erases"]["other"] == 0
    has(unit, "fr")
    has(unit, "es")
    text = after_last_banner(unit)
    first, listed = int(re.search(r"rapi: (\d+) TX", text)[1]), times(text, "languages: 2 kept")[0]
    print(f"first command to the controller at {first} ms, packs read at {listed} ms")
    assert first < listed


def test_scenario_no_memory_gives_everything_back(unit, site):
    """Each allocation of a request is refused in turn, from the block of the route to that of the handshake: `busy`
    while MQTT is still there, then 502 `memory`. Each time the heap is back, MQTT too, and nothing is stored."""
    free, boot = free_heap(unit), banners(unit)
    refused = {}
    # The first allocation is the buffer of the connection, as for any request.
    for nth in range(2, 9):
        mark, sessions = len(_log(unit)), len(unit.broker.connections())
        assert post_json(unit, "/debug/heap-refuse", {"nth": nth})[0] == 200
        result = ask(unit, "PUT", "de")
        refused[nth] = int(wait_log(unit, re.compile(r"hooks: allocation of (\d+) B refused"), mark, timeout_s=5)[1])
        text = _log(unit)[mark:]
        if nth == 2:
            failed(result, 503, "busy")
            assert len(unit.broker.connections()) == sessions and not times(text, "mqtt: yielded$")
        else:
            failed(result, 502, "download_failed", "memory")
            assert times(text, "mqtt: yielded$")
        given_back(unit, free)
    print(f"refused, in B: {refused}")
    # Reception, TCP both ways, emission, sector; the last one, of the handshake, is refused once connected.
    assert [refused[nth] for nth in range(3, 8)] == [6144, 2048, 1024, 1024, SECTOR]
    assert len(site.connections) == 1 and not site.ranges
    assert kept(unit) == ["es", "fr"] and banners(unit) == boot
    # A reading has one more allocation than the block of its route.
    assert post_json(unit, "/debug/heap-refuse", {"nth": 3})[0] == 200
    failed(ask(unit, "GET", "fr"), 503, "busy")
    has(unit, "fr")


def test_scenario_one_at_a_time_until_the_last_flash_call(unit, site):
    """While a language is downloaded, whoever asks for a change is told `busy`, until it is listed: what is asked
    next finds it, and no flash call is left. The client that asked for the first one reads nothing meanwhile."""
    site.range_s = 0.3
    with socket.create_connection(("127.0.0.1", unit.port), timeout=60) as silent:
        silent.sendall(f"PUT {PATH}de HTTP/1.1\r\nHost: {STATION}\r\nContent-Length: 0\r\n\r\n".encode())
        wait_until(lambda: site.ranges, timeout_s=30, step_s=0.05, what="the first range")
        refusals = 0
        # A removal of nothing: it needs the same place, and is not counted.
        while (answer := ask(unit, "DELETE", "ja"))["status"] != 204:
            failed(answer, 503, "busy")
            refusals += 1
            time.sleep(0.05)
        assert refusals >= 3 and kept(unit) == ["de", "es", "fr"]
        erases = info(unit)["flash_erases"]["other"]
        assert silent.recv(64).startswith(b"HTTP/1.1 200 ")
    assert info(unit)["flash_erases"]["other"] == erases
    has(unit, "de")
    assert ask(unit, "DELETE", "de")["status"] == 204


def test_scenario_access_point_opened_during_a_download(unit, site):
    """The button of the board: the download gives way to the setup network, and nothing is stored. MQTT comes back
    beside the access point, and a language is refused without a cut of MQTT until it closes."""
    free, boot, mark = free_heap(unit), banners(unit), len(_log(unit))
    site.range_s = 6
    assert post_json(unit, "/debug/ap-window", {"s": 30})[0] == 200
    assert post_json(unit, "/debug/button", {"hold_ms": 3000})[0] == 200
    thread, results = in_thread(lambda: ask(unit, "PUT", "de"))
    wait_log(unit, re.compile("wifi: access point '.*language refused \\(503 busy\\)", re.S), mark, timeout_s=30)
    thread.join(timeout=60)
    print(f"the client: {results}")
    text = _log(unit)[mark:]
    ended = times(text, r"language refused")[0] - times(text, "wifi: access point '")[0]
    print(f"refused {ended} ms after the access point")
    assert len(site.connections) == 1 and len(site.ranges) < 5
    wait_state({"port": unit.port, "auth": {}}, "connected", 60)
    sessions = len(unit.broker.connections())
    failed(ask(unit, "PUT", "de"), 503, "busy")
    assert len(unit.broker.connections()) == sessions
    wait_log(unit, re.compile("wifi: station only"), mark, timeout_s=90)
    given_back(unit, free)
    assert kept(unit) == ["es", "fr"] and banners(unit) == boot


def _stops(unit, site, path: str, body: bytes) -> None:
    """A download under way when the unit is asked to restart: it ends first, refused as `busy`."""
    site.range_s, boot, auth, mark = 1, banners(unit), _auth(unit), len(_log(unit))
    connection = http.client.HTTPConnection("127.0.0.1", unit.port, timeout=30)
    connection.request("PUT", PATH + "de", headers={"Host": STATION})
    wait_until(lambda: len(site.ranges) >= 2, timeout_s=30, step_s=0.05, what="the second range")
    status, _, doc = http_request(unit.port, "POST", path, headers={"Content-Type": "application/json", **auth},
                                  body=body, timeout=40)
    assert status == 202, (status, doc)
    wait_until(lambda: banners(unit) > boot, timeout_s=60, what="the restart")
    connection.close()
    assert len(site.ranges) <= 4
    text = _log(unit)[mark:]
    before = text[:text.index(BANNER)]
    assert "language refused (503 busy)" in before and "language: de stored" not in text
    assert before.index("language refused (503 busy)") < before.index("restart: configuration settled after")
    wait_log(unit, re.compile("languages: 2 kept"), mark, timeout_s=60)
    assert banners(unit) == boot + 1


def test_scenario_restart_during_a_download(unit, site):
    """The download ends, and the unit starts with what it had."""
    _stops(unit, site, "/api/v1/installer/restart", b"{}")
    wait_until(lambda: kept(unit) is not None, timeout_s=60, step_s=0.2, what="the packs read")
    assert kept(unit) == ["es", "fr"]
    has(unit, "es")


def test_scenario_factory_reset_during_a_download(unit, site):
    """The same; the settings are erased and the languages stay. The unit has no network after it: the console."""
    _stops(unit, site, RESET, CONFIRMED)
    assert FRESH in after_last_banner(unit)


@pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1" or os.environ.get("NOVA_L2_AUGMENT") != "1",
                    reason="NOVA_L2_CONTROL or NOVA_L2_AUGMENT not set")
def test_scenario_charge_during_a_download():
    """A charge that starts during the download ends it, and MQTT tries to connect within 2000 ms. While the charge
    runs, a language is refused without a cut of MQTT."""
    WORKDIR.mkdir(parents=True, exist_ok=True)
    with Broker() as broker, SntpServer(SNTP_PORT, ["good"]):
        mqtt, secrets = nvs_args(broker)
        with chain_unit(image_a(), WORKDIR / "charge", emu_timeout="900s", secrets=secrets or None,
                        nvs_args=("--sntp-server", GATEWAY, *mqtt)) as raw:
            emu = ChainEmu(raw)
            with packs_of(emu) as site:
                sim_post(emu, "/api/ev/stop_charge")
                wait_status(emu, ("connected",), "the vehicle connected, not charging")
                wait_state(raw, "connected", 90)
                mark, site.range_s = len(_log(emu)), 2
                thread, results = in_thread(lambda: ask(emu, "PUT", "fr"))
                wait_until(lambda: site.ranges, timeout_s=30, step_s=0.05, what="the first range")
                sim_post(emu, "/api/ev/request_charge")
                thread.join(timeout=40)
                failed(results[0], 409, "charge_in_progress")
                assert state_doc(emu)["status"]["kind"] == "charging" and kept(emu) == []
                wait_state(raw, "connected", 30)
                text = _log(emu)[mark:]
                back = times(text, "mqtt: connecting$")[0] - times(text, r"language refused \(409")[0]
                print(f"MQTT connects {back} ms after the refusal, {len(site.ranges)} ranges asked")
                assert 0 <= back <= 2000
                mark = len(_log(emu))
                failed(ask(emu, "PUT", "fr"), 409, "charge_in_progress")
                assert not times(_log(emu)[mark:], "mqtt: yielded$")
