"""L2: the language packs (change `m6-language-packs`, tasks 3.2 to 3.4; spec `language-packs`): a language is added from
the site, read by two pages at once during another download, removed while it is read, lost in the middle of a download,
and kept across a restart. Then each end of a download: an allocation refused, the access point, a restart, a factory
reset, a charge. The site is that of `download_support`, the unit that of `test_download.py`, without a controller and
with MQTT connected; the charge has a unit of its own on the chain of `test_reset.chain_unit`.

The tests run in order on one unit, and each leaves what the next one starts from: 10 additions at most are admitted
between two restarts. One update, to image B of test_ota.py. Then a board with 16 MB, and the last three on a unit of their
own, on the chain with a vehicle. What a host test proves (`api::languages`, `nvs-map` packs) is not tried again here.

L2 evidence only. Switched on by NOVA_L2_HTTP=1, NOVA_L2_MQTT=1 and NOVA_L2_SNTP=1; the charge needs NOVA_L2_CONTROL=1
and NOVA_L2_AUGMENT=1 too. Logs in `artifacts/languages/`.
"""
import contextlib
import gzip
import hashlib
import http.client
import json
import os
import random
import re
import socket
import threading
import time
from pathlib import Path

import pytest

from download_support import (OPENS, RANGE, RUNS, SNTP_PORT, UpdateSite, after_mqtt, download_unit, failed, free_heap,
                              given_back, times, use_site)
from mqtt_support import (BASE, CLIENT_ID, STACK_BOUND, Broker, main_stack_high_water, nvs_args, put, readings_of, settings,
                          wait_state)
from nvs_support import REPO, SECTOR, place, write_table
from ota_chain import (ARTIFACTS, BANNER, ChainEmu, after_last_banner, banners, post_json, sim_post, state_doc, stats, uptime_ms,
                       wait_confirmed, wait_confirmed_boot, wait_log, wait_status)
from shedding_support import SIGNAL, Pace, Plant, Pub, Relay, put_shedding
from sntp_server import SntpServer
from test_http import STATION, http_request, wait_until
from test_network import CUSTOM_AP_PSK
from test_ota import _auth, _image, _image_len, _log, _login, curl_upload
from test_reset import CONFIRMED, FRESH, RESET, chain_unit
from tls_support import GATEWAY

pytestmark = RUNS
WORKDIR = ARTIFACTS / "languages"
PATH = "/api/v1/languages/"
DATA, DATA_LEN = 0x3D0000, 0x20000  # the data partition of `partitions/min_spiffs.csv`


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
        emu.beside_packs = beside_packs(emu)  # the history and the certificate, before any language
        yield emu


def beside_packs(emu) -> bytes:
    """The data partition but for the sectors of the packs, 2 to 29: the history in 0 and 1, the broker's certificate
    in 30."""
    data = emu.read_region(DATA, DATA_LEN, WORKDIR / "data.bin")
    return data[:2 * SECTOR] + data[30 * SECTOR:]


@contextlib.contextmanager
def packs_of(emu, packs: dict[str, bytes] = PACKS):
    with PackSite(packs, WORKDIR / "certs") as site:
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


def has(emu, code: str, packs: dict[str, bytes] = PACKS) -> dict:
    """The pack is read whole, byte for byte. Its headers."""
    status, headers, body = read(emu, code)
    assert status == 200 and body == packs[code], (status, len(body))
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


def _erases_of_others(emu) -> int:
    return info(emu)["flash_erases"]["other"]


def test_scenario_answers_that_end_a_download(unit, site):
    """A pack that is not published, one of 28,609 B, one that is not gzip, a site that stops answering: 502 with the
    reason, nothing erased, nothing changed, and the heap and MQTT are back. The silent one ends within the 30 s."""
    def silent(tls, first, last, image):
        time.sleep(35)
        return False

    good = site.answer
    for reason, images, answer in (("not_published", {}, good),
                                   ("http", {"de": b"\x1f\x8b" + bytes(28_607)}, good),
                                   ("http", {"de": b"{}" * 5000}, good),
                                   ("timeout", PACKS, silent)):
        free, erases, mark = free_heap(unit), _erases_of_others(unit), len(_log(unit))
        site.images, site.answer = images, answer
        failed(ask(unit, "PUT", "de"), 502, "download_failed", reason)
        assert kept(unit) == ["es", "fr"] and _erases_of_others(unit) == erases
        given_back(unit, free)
        if reason == "timeout":
            text = _log(unit)[mark:]
            took = times(text, r"language refused \(502")[0] - times(text, "mqtt: yielded$")[0]
            print(f"silent site: refused {took} ms after the end of MQTT's session")
            assert took <= 31_000


def test_scenario_client_gone_and_an_update_asked_meanwhile(unit, site):
    """The browser is closed during the download: it goes on and the language is listed. An update asked meanwhile is
    refused `busy`."""
    free, site.range_s, mark = free_heap(unit), 1, len(_log(unit))
    with socket.create_connection(("127.0.0.1", unit.port), timeout=60) as client:
        client.sendall(f"PUT {PATH}de HTTP/1.1\r\nHost: {STATION}\r\nContent-Length: 0\r\n\r\n".encode())
        wait_until(lambda: site.ranges, timeout_s=30, step_s=0.05, what="the first range")
        status, _, doc = post_json(unit, "/api/v1/installer/firmware/download", {"version": "v1.2.0"},
                                   headers=_auth(unit))
        assert (status, doc["error"]["code"]) == (503, "busy"), doc
    wait_log(unit, re.compile("language: de stored"), mark, timeout_s=40)
    assert kept(unit) == ["de", "es", "fr"]
    has(unit, "de")
    given_back(unit, free)


def test_scenario_fourth_language_and_ten_in_an_hour(unit, site):
    """A fourth language is refused without a connection, and does not count. Failed downloads do: after five of them
    here, ten since the start, the next one is `too_soon`, with nothing opened and MQTT left connected."""
    failed(ask(unit, "PUT", "it"), 409, "languages_full")
    assert not site.connections and kept(unit) == ["de", "es", "fr"]
    site.images = {}
    for _ in range(5):  # after 4 answers above and the client that left
        wait_state({"port": unit.port, "auth": {}}, "connected", 90)
        failed(ask(unit, "PUT", "es"), 502, "download_failed", "not_published")
    free, erases, opened, mark = free_heap(unit), _erases_of_others(unit), len(site.connections), len(_log(unit))
    result = ask(unit, "PUT", "es")
    failed(result, 409, "too_soon")
    assert 3000 <= result["doc"]["error"]["retry_after_s"] <= 3600, result
    assert len(site.connections) == opened == 5 and not times(_log(unit)[mark:], "mqtt: yielded$")
    assert _erases_of_others(unit) == erases and kept(unit) == ["de", "es", "fr"]
    given_back(unit, free)


def test_scenario_update_keeps_the_languages(unit):
    """An update from one image to the next, with three languages kept. A language asked for during it is refused. The
    new image serves the packs with the version of the old one; the page's `PUT` fails without the site and changes
    nothing, and with it brings the language to the new version, three being kept. The history and the certificate are
    as they were before the first language."""
    old, boots = info(unit)["build"], banners(unit)
    etag = has(unit, "de")["ETag"]
    result: dict = {}
    body = _image("NOVA_L2_OTA_B", "nova-test-esp32s3-b.bin")
    token = _login(unit)
    upload = threading.Thread(target=lambda: result.update(
        curl_upload(unit, body, WORKDIR, token=token, extra=("--limit-rate", "100k"))), daemon=True)
    upload.start()
    wait_until(lambda: (state_doc(unit)["firmware_update"] or {}).get("received_bytes"), timeout_s=60,
               what="the update receiving")
    failed(ask(unit, "PUT", "de"), 409, "update_in_progress")
    upload.join(timeout=200)
    assert result["status"] == 202, result
    wait_confirmed_boot(unit, boots, "b")
    build = info(unit)["build"]
    wait_until(lambda: "languages" in info(unit), timeout_s=60, step_s=0.2, what="the packs read")
    former = [{"code": code, "version": old} for code in ("de", "es", "fr")]
    assert build != old and sorted(info(unit)["languages"], key=lambda one: one["code"]) == former
    assert has(unit, "de")["ETag"] == etag
    newer = pack(4, 22_000)
    with packs_of(unit) as site, socket.socket() as closed:
        closed.bind(("127.0.0.1", 0))
        real, site.port = site.port, closed.getsockname()[1]  # nothing listens there
        use_site(unit, site)
        failed(ask(unit, "PUT", "de"), 502, "download_failed", "tcp")
        assert has(unit, "de")["ETag"] == etag
        site.port, site.images = real, {"de": newer}
        use_site(unit, site)
        added(ask(unit, "PUT", "de"))
    status, headers, got = read(unit, "de", known=etag)
    assert (status, got) == (200, newer) and headers["ETag"] != etag
    versions = {one["code"]: one["version"] for one in info(unit)["languages"]}
    assert versions == {"de": build, "es": old, "fr": old}
    assert ask(unit, "DELETE", "de")["status"] == 204
    assert beside_packs(unit) == unit.beside_packs


def test_scenario_factory_reset_during_a_download(unit, site):
    """The same; the settings are erased and the languages stay. The unit has no network after it: the console."""
    _stops(unit, site, RESET, CONFIRMED)
    assert FRESH in after_last_banner(unit)


def board_of_16_mb(merged: Path, workdir: Path) -> tuple[Path, int, int]:
    """The same image as the USB file of a 16 MB board: its table, its flash size in the header of the bootloader (at 0
    on esp32s3), blank up to the end. The data partition: its offset and its length."""
    workdir.mkdir(parents=True, exist_ok=True)
    flash = bytearray(merged.read_bytes().ljust(0x100_0000, b"\xff"))
    flash[3] = 4 << 4 | flash[3] & 0xF
    hashed = _image_len(flash) - 32
    flash[hashed:hashed + 32] = hashlib.sha256(flash[:hashed]).digest()
    path = workdir / "16mb.bin"
    path.write_bytes(flash)
    kinds = {"app": 0, "data": 1, "nvs": 2, "ota": 0, "ota_0": 0x10, "ota_1": 0x11, "spiffs": 0x82, "coredump": 3}
    lines = [line for line in (REPO / "partitions/openevse_16mb.csv").read_text().splitlines()
             if line.strip() and not line.startswith("#")]
    rows = [(kinds[kind], kinds[sub], int(offset, 0), int(size, 0), name.encode(), 0)
            for name, kind, sub, offset, size in ([cell.strip() for cell in line.split(",")[:5]] for line in lines)]
    write_table(path, rows)
    data = next(row for row in rows if row[4] == b"spiffs")
    return path, data[2], data[3]


def test_scenario_every_language_on_16_mb():
    """The same firmware on a 16 MB board: every language is added and none is refused, with a restart after ten, the
    most in an hour. All are there after another restart, listed once the charger runs, and one is then replaced. The
    history and the certificate keep their sectors, and nothing is written after the last place."""
    workdir = WORKDIR / "16mb"
    codes = ("fr", "es", "de", "cs", "nl", "it", "pt", "zh", "ja", "ko", "hu")
    packs = {code: pack(20 + n, 21_000) for n, code in enumerate(codes)}
    image, start, length = board_of_16_mb(image_a(), workdir)
    with download_unit(image, workdir) as unit:
        def beside(name: str) -> tuple[bytes, bytes, bytes]:
            data = unit.read_region(start, length, workdir / name)
            return data[:2 * SECTOR], data[30 * SECTOR:32 * SECTOR], data[88 * SECTOR:]

        def restarted() -> None:
            boot = banners(unit)
            assert post_json(unit, "/api/v1/installer/restart", {}, headers=_auth(unit))[0] == 202
            wait_until(lambda: banners(unit) > boot, timeout_s=60, what="the restart")
            wait_until(lambda: kept(unit) is not None, timeout_s=60, step_s=0.2, what="the packs read")

        def add(code: str) -> None:
            wait_state({"port": unit.port, "auth": {}}, "connected", 90)
            wait_until(lambda: state_doc(unit)["clock"]["state"] == "synced", timeout_s=90, what="the time known")
            added(ask(unit, "PUT", code))

        with packs_of(unit, packs) as site:
            wait_until(lambda: kept(unit) == [], timeout_s=30, what="the packs read, none kept")
            before = beside("before.bin")
            assert not before[2].strip(b"\xff")
            for code in codes[:10]:
                add(code)
            restarted()
            use_site(unit, site)
            add(codes[10])
            assert kept(unit) == sorted(codes)
            print(f"free heap with every language: {free_heap(unit)} B")
            assert beside("after.bin") == before

            restarted()
            assert kept(unit) == sorted(codes)
            text = after_last_banner(unit)
            first, listed = int(re.search(r"rapi: (\d+) TX", text)[1]), times(text, "languages: 11 kept")[0]
            print(f"first command to the controller at {first} ms, every pack read at {listed} ms")
            assert first < listed
            for code in codes:
                has(unit, code, packs)

            # The spare place: the former pack stays until the new one is whole.
            packs["ko"] = pack(40, 24_000)
            use_site(unit, site)
            add("ko")
            assert kept(unit) == sorted(codes)
            for code in codes:
                has(unit, code, packs)
            assert beside("end.bin") == before


def test_scenario_name_not_found_keeps_mqtt():
    """The name of the site is not found: 502 `dns`, and MQTT never left. A unit of its own, whose resolver does not
    answer (as in test_download_site.py)."""
    if os.environ.get("NOVA_L2_TLS_STALL") != "1":
        pytest.skip("NOVA_L2_TLS_STALL not set: needs unprivileged user namespaces, which CI's runners refuse")
    workdir = WORKDIR / "no-name"
    workdir.mkdir(parents=True, exist_ok=True)
    resolvers = workdir / "resolv.conf"
    resolvers.write_text("nameserver 192.0.2.1\n")
    there = ("unshare", "-Urm", "sh", "-c", 'mount --bind "$0" /etc/resolv.conf && exec "$@"', str(resolvers))
    with download_unit(image_a(), workdir, prefix=there) as unit:
        wait_until(lambda: state_doc(unit)["clock"]["state"] == "synced", timeout_s=90, what="the time known")
        wait_confirmed(unit)
        wait_until(lambda: "languages" in info(unit), timeout_s=30, what="the packs read")
        free, sessions, mark = free_heap(unit), len(unit.broker.connections()), len(_log(unit))
        failed(ask(unit, "PUT", "fr"), 502, "download_failed", "dns")
        assert not times(_log(unit)[mark:], "mqtt: yielded$") and len(unit.broker.connections()) == sessions
        given_back(unit, free)


vehicle = pytest.mark.skipif(any(os.environ.get(name) != "1" for name in ("NOVA_L2_CONTROL", "NOVA_L2_AUGMENT")),
                             reason="NOVA_L2_CONTROL or NOVA_L2_AUGMENT not set")


@pytest.fixture(scope="module")
def charger():
    """One unit on the full chain with MQTT, its commands accepted: the three tests below, in order."""
    WORKDIR.mkdir(parents=True, exist_ok=True)
    with Broker(config_extra="log_type subscribe") as broker, SntpServer(SNTP_PORT, ["good"]):
        mqtt, secrets = nvs_args(broker)
        with chain_unit(image_a(), WORKDIR / "charge", emu_timeout="900s", secrets=secrets or None,
                        nvs_args=("--sntp-server", GATEWAY, *mqtt, "--mqtt-accept-commands")) as raw:
            pub = Pub(broker)
            try:
                yield ChainEmu(raw), broker, pub
            finally:
                pub.close()


def _subscriptions(broker) -> int:
    return len(broker.log_lines(f" {BASE}/set/+"))


def _sessions(broker) -> int:
    """Those of the charger: the test's publishers are clients too."""
    return len(broker.log_lines(f" as {CLIENT_ID} "))


def _subscribed(raw, broker, before: int) -> None:
    """MQTT is connected again and takes commands."""
    wait_until(lambda: _subscriptions(broker) > before, timeout_s=60, what="the command subscription")
    wait_state(raw, "connected", 60)


@vehicle
def test_scenario_charge_during_a_download(charger):
    """A charge that starts during the download ends it, and MQTT tries to connect within 2000 ms. While the charge
    runs, a language is refused without a cut of MQTT."""
    emu, _, _ = charger
    raw = emu.unit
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


@vehicle
def test_scenario_asked_in_a_loop_during_a_charge(charger):
    """A language is asked for again and again during a charge: each is refused, the MQTT session stays, and the
    overrun signal and an Off sent over MQTT act in their usual time."""
    emu, broker, pub = charger
    raw = emu.unit
    before = _subscriptions(broker)
    put(raw, settings(broker, accept_commands=True, grid_overrun_topic=SIGNAL, grid_overrun_delay_s=10))
    _subscribed(raw, broker, before)
    plant = Plant(raw, pub)
    plant.house_w, plant.running = 1000, True
    relay = Relay(raw)
    try:
        put_shedding(raw, {"enabled": True, "power_limit_w": 9000, "current_limit_ma": None, "refresh_delay_s": 10,
                           "fallback": "min", "rise_filter_s": 0})
        wait_until(lambda: (now := state_doc(emu))["shedding"]["state"] == "active"
                   and now["status"]["kind"] == "charging" and now["limits"]["permitted_ma"] == 16_000,
                   timeout_s=120, what="a charge at 16 A under load shedding")
        sessions, mark, answers, halt = _sessions(broker), len(_log(emu)), [], threading.Event()

        def loop() -> None:
            while not halt.wait(0.1):
                answers.append(ask(emu, "PUT", "fr"))

        asking = threading.Thread(target=loop, daemon=True)
        asking.start()
        try:
            pace, on = Pace(raw), relay.ms(time.monotonic())
            pub.send(SIGNAL, "ON")
            cut_s = (relay.wait("SC 6 V", on, 30) - on) * pace.ratio() / 1000
            off = relay.ms(time.monotonic())
            pub.send(f"{BASE}/set/mode", "off")
            stop_ms = relay.wait("FS", off, 10) - off
        finally:
            halt.set()
            asking.join(timeout=30)
        print(f"overrun signal: 6 A after {cut_s:.1f} s (delay 10 s); Off over MQTT: `$FS` after {stop_ms:.0f} ms; "
              f"{len(answers)} requests refused meanwhile")
        assert abs(cut_s - 10) <= 2 and stop_ms <= 2000
        assert len(answers) > 20
        for answer in answers:
            failed(answer, 409, "charge_in_progress")
        assert _sessions(broker) == sessions > 0 and not times(_log(emu)[mark:], "mqtt: yielded$")
    finally:
        plant.close()


@vehicle
def test_scenario_commands_during_a_cut_without_a_charge(charger):
    """No charge runs: an Off and the overrun signal sent while MQTT is away are lost, and those sent once it is back
    act."""
    emu, broker, pub = charger
    raw = emu.unit
    sim_post(emu, "/api/ev/stop_charge")
    pub.send(SIGNAL, "OFF")
    pub.send(f"{BASE}/set/mode", "normal")
    wait_until(lambda: state_doc(emu)["mode"] == "normal", timeout_s=10, what="mode Normal")
    wait_status(emu, ("connected", "paused"), "no charge")
    with packs_of(emu) as site:
        site.range_s, mark, before = 2, len(_log(emu)), _subscriptions(broker)
        thread, results = in_thread(lambda: ask(emu, "PUT", "de"))
        wait_log(emu, re.compile("mqtt: yielded"), mark, timeout_s=30)
        time.sleep(1)
        pub.send(f"{BASE}/set/mode", "off")
        pub.send(SIGNAL, "ON")
        thread.join(timeout=40)
        added(results[0])
        _subscribed(raw, broker, before)
        time.sleep(3)
        signal = readings_of(raw)["grid_overrun"]  # still the OFF sent before the download
        assert state_doc(emu)["mode"] == "normal" and signal["value_milli"] == 0, signal
        pub.send(f"{BASE}/set/mode", "off")
        pub.send(SIGNAL, "ON")
        wait_until(lambda: state_doc(emu)["mode"] == "off"
                   and (readings_of(raw)["grid_overrun"] or {}).get("value_milli") == 1000,
                   timeout_s=10, what="the second Off and signal")
