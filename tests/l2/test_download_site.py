"""L2: what the site may answer during a download (change `m6-github-update`, task 4.1; spec `published-updates`, and
`firmware-update` for the size): refusals on the first range, where nothing is erased, then failures in the middle and
at the end. Nothing is switched by any of them, the hold is released, MQTT comes back and the heap with it.

The tests run in order on one unit without a controller, which installs nothing. "No name found" has a unit of its own.

L2 evidence only. Needs NOVA_L2_HTTP=1, NOVA_L2_MQTT=1 and NOVA_L2_SNTP=1, esp32s3 only. Logs in
`artifacts/download-site/`.
"""
import os

import pytest

from download_support import (ENDED, OPENS, RUNS, after_mqtt, download, download_unit, failed, free_heap, given_back,
                              headers, images_of_the_site, pages, published, ready_site, start, times, update_over,
                              wait_received)
from nvs_support import SECTOR
from ota_chain import ARTIFACTS, USER_STORED, banners, post_json, state_doc, wait_log
from test_http import wait_until
from test_ota import _erases, _log, _otadata
from tls_support import GATEWAY, Server, silent

pytestmark = RUNS
WORKDIR = ARTIFACTS / "download-site"
SLOT_BYTES = 1_966_080
LONG_BYTES = 2_026_720
SPARE = 512
STORE_WAIT_MS = 10_000 - 10  # the unit writes its lines a few ms after what they tell
REOPEN_WAIT_MS = 2000
DOWNLOAD_MAX_MS = 300_000


@pytest.fixture(scope="module")
def images():
    images = images_of_the_site()
    site = images["site"]
    good = site["v1.2.0"]
    other_chip, other_project = bytearray(good), bytearray(good)
    other_chip[12:14] = b"\x00\x00"  # the `chip_id` of the ESP32
    other_project[80:112] = b"another-project".ljust(32, b"\0")
    damaged = bytearray(published(good, "v2.0.2"))
    damaged[1_000_000] ^= 0x01
    site |= {"v2.0.0": published(other_chip, "v2.0.0"), "v2.0.1": published(other_project, "v2.0.1"),
             "v2.0.2": bytes(damaged), "v2.0.3": published(good, "v2.0.3") + bytes(SPARE),
             "v2.0.4": published(good, "v2.0.4") + bytes(LONG_BYTES - len(good))}
    return images


@pytest.fixture(scope="module")
def unit(images):
    with download_unit(images["a_merged"], WORKDIR) as emu:
        yield emu


@pytest.fixture
def site(unit, images):
    """Around each test: nothing is switched, no restart, everything given back."""
    with ready_site(unit, images, WORKDIR) as site:
        free, otadata, boots = free_heap(unit), _otadata(unit, WORKDIR), banners(unit)
        yield site
        update_over(unit)
        assert _otadata(unit, WORKDIR) == otadata and banners(unit) == boots
        given_back(unit, free)


def _other(status: int, more: str = ""):
    """An answer that is not the range asked for, with a text that does not fit one range."""
    def answer(tls, first, last, image):
        tls.sendall(f"HTTP/1.1 {status} Other\r\nContent-Length: 9000\r\n{more}\r\n".encode() + b"x" * 9000)
    return answer


def _whole(tls, first, last, image) -> None:
    """The range is ignored: the whole image, in the longest records there are."""
    tls.sendall(f"HTTP/1.1 200 OK\r\nContent-Length: {len(image)}\r\n\r\n".encode())
    for at in range(0, len(image), 16_384):
        tls.sendall(image[at:at + 16_384])


# --- on the first range -------------------------------------------------------------------------------------------

@pytest.mark.parametrize("version,status,code,reason", [
    ("v9.9.9", 502, "download_failed", "not_published"),
    ("v2.0.0", 422, "invalid_image", "chip"),
    ("v2.0.1", 422, "invalid_image", "version"),
    ("v2.0.4", 413, "image_too_large", None),
])
def test_scenario_file_that_is_not_the_one_asked_for(unit, site, version, status, code, reason):
    """No such version, another chip, another project, larger than the slot: one range, nothing erased."""
    erases = _erases(unit)
    got, doc = download(unit, version)
    failed({"status": got, "doc": doc}, status, code, reason)
    if status == 413:
        assert doc["error"]["max_bytes"] == SLOT_BYTES
    assert site.ranges == [(0, 1)] and _erases(unit) == erases


@pytest.mark.parametrize("name", ["redirection", "whole image", "range refused"])
def test_scenario_answer_that_is_not_the_range(unit, site, name):
    """`http` after one request, with nothing erased. The address of the redirection is not contacted."""
    erases = _erases(unit)
    with Server(silent) as elsewhere:
        site.answer = {"redirection": _other(302, f"Location: https://{GATEWAY}:{elsewhere.port}/nova.bin\r\n"),
                       "whole image": _whole, "range refused": _other(416)}[name]
        status, doc = download(unit, "v1.2.0")
        failed({"status": status, "doc": doc}, 502, "download_failed", "http")
        assert not elsewhere.connections
    assert site.ranges == [(0, 1)] and _erases(unit) == erases


def test_scenario_false_site(unit, site):
    """The certificate is for another name: `tls_certificate`, no request leaves the charger, nothing is erased."""
    erases, site.false = _erases(unit), True
    status, doc = download(unit, "v1.2.0")
    failed({"status": status, "doc": doc}, 502, "download_failed", "tls_certificate")
    assert len(site.connections) == 1 and not site.ranges and _erases(unit) == erases


def test_scenario_low_heap_at_the_start(unit, site):
    """The heap has no room for an update: `busy`, and no connection is opened."""
    status, _, held = post_json(unit, "/debug/heap-leave", {"bytes": 50_000, "ms": 15_000})
    assert status == 200, (status, held)
    status, doc = download(unit, "v1.2.0")
    failed({"status": status, "doc": doc}, 503, "busy")
    assert not site.connections
    wait_until(lambda: post_json(unit, "/debug/heap-leave", {"bytes": 0})[0] == 200, timeout_s=40,
               what="the heap released")


def test_scenario_setting_that_cannot_be_stored(unit, site):
    """A mode set by the user is not stored: `busy` 10 s later, no connection is opened."""
    mark = len(_log(unit))
    assert post_json(unit, "/debug/config-delay", {"ms": 20_000})[0] == 200
    try:
        assert post_json(unit, "/api/v1/commands/mode", {"mode": "off"})[0] == 200
        status, doc = download(unit, "v1.2.0")
    finally:
        assert post_json(unit, "/debug/config-delay", {"ms": 0})[0] == 200
    wait_log(unit, USER_STORED, mark, timeout_s=40)
    text = _log(unit)[mark:]
    mark = len(_log(unit))
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
    wait_log(unit, USER_STORED, mark, timeout_s=10)
    failed({"status": status, "doc": doc}, 503, "busy")
    took = after_mqtt(text, r"ota: upload refused \(503")
    assert took < after_mqtt(text, "config: UserStored$"), "stored before the end: nothing was shown"
    print(f"`busy` {took} ms after the end of MQTT's session")
    assert STORE_WAIT_MS <= took <= 15_000 and not site.connections


# --- after it -----------------------------------------------------------------------------------------------------

def test_scenario_range_in_pieces_then_a_false_site(unit, site):
    """Headers alone and then the range in three records, headers with the whole range, headers with the start of it,
    in turn: every range is accepted. The connection is lost at 600,000 B and the next certificate is for another name:
    `tls_certificate` at once, without another opening."""
    def in_pieces(tls, first, last, image):
        data = image[first:last + 1]
        said, turn = headers(first, data, len(image)), first // SECTOR % 3
        parts = ([said, data[:1000], data[1000:3000], data[3000:]], [said + data], [said + data[:100], data[100:]])
        for part in parts[turn]:
            tls.sendall(part)
        if first >= 300_000:
            site.false = True

    site.answer, site.cuts = in_pieces, [600_000]
    status, doc = download(unit, "v1.2.0")
    failed({"status": status, "doc": doc}, 502, "download_failed", "tls_certificate")
    assert site.ranges == [(first, 1) for first in range(0, 600_000, SECTOR)] and len(site.connections) == 2


def test_scenario_size_changed(unit, site):
    """A later answer gives another total: `http`, without another connection."""
    def another_total(tls, first, last, image):
        pages(tls, first, last, image + bytes(SPARE) if first == 20 * SECTOR else image)

    site.answer = another_total
    status, doc = download(unit, "v1.2.0")
    failed({"status": status, "doc": doc}, 502, "download_failed", "http")
    assert site.ranges[-1] == (20 * SECTOR, 1) and len(site.connections) == 1


def test_scenario_site_that_closes_after_each_answer(unit, site):
    """Ten connections at most, at least 2 s apart, then `tcp`."""
    def once(tls, first, last, image):
        pages(tls, first, last, image)
        return False

    site.answer, mark = once, len(_log(unit))
    status, doc = download(unit, "v1.2.0")
    failed({"status": status, "doc": doc}, 502, "download_failed", "tcp")
    assert site.ranges == [(n * SECTOR, n + 1) for n in range(10)]
    wait_until(lambda: len(ENDED.findall(_log(unit)[mark:])) == 10, timeout_s=5, what="ten connections ended")
    text = _log(unit)[mark:]
    ended, opened = [int(ms) for ms, _, _ in ENDED.findall(text)], times(text, OPENS)
    pauses = [b - a for a, b in zip(ended, opened[1:])]
    print(f"{min(pauses)} to {max(pauses)} ms from the end of a connection to the next one")
    assert len(opened) == len(site.connections) == 10 and min(pauses) >= REOPEN_WAIT_MS


def test_scenario_internet_lost(unit, site):
    """The connection is lost at 600,000 B and the site answers nothing any more: three openings, then 502 within the
    300 s of a download."""
    site.cuts = [600_000]
    mark = len(_log(unit))
    thread, result = start(unit, "v1.2.0")
    wait_received(unit, 300_000)
    site.mute = True
    thread.join(timeout=300)
    failed(result, 502, "download_failed", "timeout")
    ends = wait_until(lambda: len(found := ENDED.findall(_log(unit)[mark:])) == 4 and found, timeout_s=5,
                      what="four connections ended")
    took = after_mqtt(_log(unit)[mark:], r"ota: upload refused \(502")
    print(f"connections ended: {ends}, the download {took} ms after the end of MQTT's session")
    assert took <= DOWNLOAD_MAX_MS
    assert [reason for _, _, reason in ends] == ["tcp", "timeout", "timeout", "timeout"]


@pytest.mark.parametrize("version,reasons", [("v2.0.2", ("checksum", "sha256")), ("v2.0.3", ("length",))])
def test_scenario_image_wrong_at_its_end(unit, site, images, version, reasons):
    """One byte changed on the way, then a site that announces 512 B more than the image holds: 422 once it is all
    there, without a switch."""
    status, doc = download(unit, version)
    assert (status, doc["error"]["code"]) == (422, "invalid_image") and doc["error"]["reason"] in reasons, doc
    print(f"{len(site.ranges)} ranges of {-(-len(images['site'][version]) // SECTOR)}")


# --- a name that is not found -------------------------------------------------------------------------------------

def test_scenario_charger_without_internet(images):
    """The name of the site is not found: `dns` after one try, within 15 s of the end of MQTT's session, and nothing is
    erased. esp-emu asks the resolvers of the host, and would find the real site: it runs with one that does not
    answer."""
    if os.environ.get("NOVA_L2_TLS_STALL") != "1":
        pytest.skip("NOVA_L2_TLS_STALL not set: needs unprivileged user namespaces, which CI's runners refuse")
    workdir = WORKDIR / "no-name"
    workdir.mkdir(parents=True, exist_ok=True)
    resolvers = workdir / "resolv.conf"
    resolvers.write_text("nameserver 192.0.2.1\n")
    there = ("unshare", "-Urm", "sh", "-c", 'mount --bind "$0" /etc/resolv.conf && exec "$@"', str(resolvers))
    with download_unit(images["a_merged"], workdir, prefix=there) as unit:
        wait_until(lambda: state_doc(unit)["clock"]["state"] == "synced", timeout_s=90, what="the time known")
        free, erases = free_heap(unit), _erases(unit)
        status, doc = download(unit, "v1.2.0")
        failed({"status": status, "doc": doc}, 502, "download_failed", "dns")
        update_over(unit)
        text = _log(unit)
        assert len(ENDED.findall(text)) == 1 and _erases(unit) == erases
        took = after_mqtt(text, r"ota: upload refused \(502")
        print(f"`dns` {took} ms after the end of MQTT's session")
        assert took <= 15_000
        given_back(unit, free)
