"""L2: what stops the unit during a download (change `m6-github-update`, task 4.1; spec `published-updates`): a restart,
a factory reset, a power cut at the three moments (in a sector, between the two calls of the switch, in the first 30 s
of the new image), and the empty record that `embedded-tls` 0.19.0 does not survive. Each time the image of before
starts again, with what the user had set.

The tests run in order on one unit without a controller; the factory reset comes last. The cuts between two flash calls
are those of `POST /debug/ota-reset` (test_ota_hooks.py), the last one is the chip held in reset.

L2 evidence only. Needs NOVA_L2_HTTP=1, NOVA_L2_MQTT=1 and NOVA_L2_SNTP=1, esp32s3 only. Logs in
`artifacts/download-restart/`.
"""
import re
import threading

import pytest

from download_support import (ENDED, OFF_STORED_S, RUNS, download_unit, failed, headers, images_of_the_site,
                              ready_site, start, times, use_site, wait_received)
from nvs_support import SECTOR
from ota_chain import (ARTIFACTS, USER_STORED, after_last_banner, banners, build_suffix, post_json, state_doc,
                       uptime_ms, wait_log)
from test_flash_churn import OBSERVED_OFF
from test_http import http_request, wait_until
from test_ota import _auth, _log, _otadata
from test_ota_hooks import RESET_LINE, _slot_calls
from test_reset import CONFIRMED, FRESH, RESET
from test_smoke_chain import _control
from tls_support import DATA, Issuer, RawSession, Server

pytestmark = RUNS
WORKDIR = ARTIFACTS / "download-restart"
RESTART = "/api/v1/installer/restart"
REOPEN_WAIT_MS = 2000
ACCEPTED = r"ota: upload \d+: \d+ B into ota_1"
REFUSED = re.compile(r"ota: upload refused \((.+)\)")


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


def _runs(emu, suffix: str, boot: int) -> None:
    """The unit has started once more, on this image."""
    wait_until(lambda: banners(emu) > boot, timeout_s=120, what="the restart", step_s=0.2)
    wait_until(lambda: build_suffix(emu) == suffix, timeout_s=120, what=f"image {suffix} on the API", step_s=0.5)
    assert banners(emu) == boot + 1


def _busy_or_silent(emu, thread, result: dict, mark: int) -> None:
    """`busy`, or no answer at all: a restart that settles at once resets the chip before the answer leaves, and the
    client waits on a silent connection (spec `local-api`). Never another answer, received or written on the console.
    The caller then checks that the unit did restart."""
    thread.join(timeout=30)
    if "status" in result:
        failed(result, 503, "busy")
    assert set(REFUSED.findall(_log(emu)[mark:])) <= {"503 busy"}


def _off(emu) -> None:
    mark = len(_log(emu))
    assert post_json(emu, "/api/v1/commands/mode", {"mode": "off"})[0] == 200
    wait_log(emu, USER_STORED, mark, timeout_s=OFF_STORED_S, step_s=0.1)


def _still_off(emu) -> None:
    """The mode was kept. Back to normal for the next test."""
    assert state_doc(emu)["mode"] == "off"
    mark = len(_log(emu))
    assert post_json(emu, "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
    wait_log(emu, USER_STORED, mark, timeout_s=10)


def _ask_restart(emu, auth: dict) -> None:
    status, _, doc = post_json(emu, RESTART, {}, headers=auth)
    assert status == 202, (status, doc)


@pytest.mark.parametrize("moment", ["sector", "switch"])
def test_scenario_power_cut_during_a_download(unit, site, images, moment):
    """In the middle of a sector, then between the erase and the write of the switch: the image of before starts, and
    what says so was not touched."""
    otadata, boot, mark = _otadata(unit, WORKDIR), banners(unit), len(_log(unit))
    # Call 1002 is the second of the four writes of a sector.
    calls, kind = {"sector": (1002, "slot-write"),
                   "switch": (_slot_calls(images["site"]["v1.2.0"]) + 1, "otadata-erase")}[moment]
    assert post_json(unit, "/debug/ota-reset", {"calls": calls})[0] == 200
    start(unit, "v1.2.0")
    _runs(unit, "a", boot)
    cut = RESET_LINE.search(_log(unit)[mark:])
    print(f"power cut: {cut.group(0)}, {len(site.ranges)} ranges asked")
    assert (int(cut[1]), cut[2]) == (calls, kind)
    assert _otadata(unit, WORKDIR) == otadata


def test_scenario_restart_during_a_download(unit, site):
    """The download ends with `busy`, no range is asked for any more, and the image of before starts."""
    site.range_s = 0.1
    otadata, boot, auth, mark = _otadata(unit, WORKDIR), banners(unit), _auth(unit), len(_log(unit))
    thread, result = start(unit, "v1.2.0")
    wait_received(unit, 20 * SECTOR)
    _ask_restart(unit, auth)
    asked = len(site.ranges)
    _busy_or_silent(unit, thread, result, mark)
    _runs(unit, "a", boot)
    print(f"restart: {len(site.ranges) - asked} ranges asked after its answer, {result or 'no answer'}")
    assert len(site.ranges) - asked <= 3  # one each 0.1 s, and a restart is seen within 0.25 s
    assert len(site.connections) == 1 and _otadata(unit, WORKDIR) == otadata


def test_scenario_restart_and_off_during_a_reconnection(unit, site):
    """The connection is lost. Before the next one may open, 2 s later, the user sets Off and an installer asks for a
    restart: no connection is opened any more, and the image of before starts in mode Off. The console shows that both
    came in those 2 s: on a host too slow for it this test fails, it does not pass for another reason."""
    site.range_s, site.cuts = 0.1, [20 * SECTOR]
    boot, auth, mark = banners(unit), _auth(unit), len(_log(unit))
    thread, result = start(unit, "v1.2.0")
    wait_log(unit, ENDED, mark, step_s=0.05)
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "off"})[0] == 200
    _ask_restart(unit, auth)
    _busy_or_silent(unit, thread, result, mark)
    _runs(unit, "a", boot)
    text = _log(unit)[mark:]
    ended, asked = int(ENDED.search(text)[1]), times(text, "restart: answer written")[0]
    off, stored = int(OBSERVED_OFF.search(text)[2]), int(USER_STORED.search(text)[1])
    print(f"connection ended, Off {off - ended} ms later, stored {stored - ended} ms, restart {asked - ended} ms")
    assert ended <= off <= asked < ended + REOPEN_WAIT_MS
    assert stored < times(text, "restart: configuration settled")[0]
    assert len(site.connections) == 1
    _still_off(unit)


def test_scenario_off_while_a_connection_opens_then_power_cut_on_trial(unit, site):
    """The connection is lost, and the site takes 3 s to answer the next one: an Off sent meanwhile is stored within
    5 s. The download completes and the new image starts in mode Off. The power is cut in its first 30 s: the image of
    before starts, in mode Off too."""
    site.cuts, site.hello_s = [100 * SECTOR], 3
    boot = banners(unit)
    thread, result = start(unit, "v1.2.0")
    wait_until(lambda: len(site.connections) == 2, timeout_s=120, what="the second connection", step_s=0.05)
    asked = len(site.ranges)
    _off(unit)
    assert len(site.ranges) == asked, "the connection was open before the Off was stored"
    thread.join(timeout=120)
    assert result.get("status") == 202, result
    _runs(unit, "b", boot)
    assert state_doc(unit)["mode"] == "off"
    at = uptime_ms(unit)
    assert at < 25_000, "too late for a cut on trial"
    assert _control(unit.control_port, "en low") == "ok"
    assert _control(unit.control_port, "en high") == "ok"
    _runs(unit, "a", boot + 1)
    print(f"power cut {at} ms after the start of the new image")
    _still_off(unit)


def test_scenario_empty_record_after_the_first_range(unit, site, images):
    """An empty record restarts the unit as long as `embedded-tls` panics on it (design, failure modes). Restarted or
    not, the image of before runs and nothing is switched. The site sends it once the unit has accepted the first range,
    which starts the erase of the slot."""
    chain, image = Issuer(WORKDIR / "certs").chain("site", "inter-rsa"), images["site"]["v1.2.0"]

    def answers(sock, seen):
        session = RawSession(sock)
        session.flight(*chain)
        session.send()
        session.client_finished()
        session.client.open(session._read_record())
        session.seal(DATA, headers(0, image[:SECTOR], len(image)))
        session.seal(DATA, image[:SECTOR])
        session.send()
        wait_until(lambda: times(_log(unit)[mark:], ACCEPTED), timeout_s=10, step_s=0.02, what="the range accepted")
        accepted.set()
        session.seal_inner(b"")
        session.send()
        session.received_data()

    otadata, boot, mark, accepted = _otadata(unit, WORKDIR), banners(unit), len(_log(unit)), threading.Event()
    with Server(answers) as raw:
        use_site(unit, raw)
        _, result = start(unit, "v1.2.0")
        wait_until(lambda: banners(unit) > boot or "status" in result, timeout_s=60, what="the end of the download")
    print(f"empty record: {banners(unit) - boot} restart, {result}")
    assert accepted.is_set(), "the first range was not accepted"
    assert banners(unit) > boot or result["status"] == 502
    wait_until(lambda: build_suffix(unit) == "a", timeout_s=60, what="image a on the API")
    assert _otadata(unit, WORKDIR) == otadata


def test_scenario_factory_reset_during_a_download(unit, site):
    """The download ends with `busy`, the settings are erased, nothing is switched, and the image of before starts
    with no record."""
    site.range_s = 0.1
    otadata, boot, auth, mark = _otadata(unit, WORKDIR), banners(unit), _auth(unit), len(_log(unit))
    thread, result = start(unit, "v1.2.0")
    wait_received(unit, 20 * SECTOR)
    status, _, doc = http_request(unit.port, "POST", RESET, headers={"Content-Type": "application/json", **auth},
                                  body=CONFIRMED, timeout=40)
    assert status == 202, (status, doc)
    asked = len(site.ranges)
    _busy_or_silent(unit, thread, result, mark)
    wait_until(lambda: banners(unit) > boot, timeout_s=120, what="the restart")
    wait_until(lambda: FRESH in after_last_banner(unit), timeout_s=30, what="a unit with no record")
    assert "running ota_0" in after_last_banner(unit) and _otadata(unit, WORKDIR) == otadata
    assert len(site.ranges) - asked <= 3
