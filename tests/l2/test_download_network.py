"""L2: the network lost during a download, and Nova's own restart after a setup (change `m6-github-update`, task 4.1;
spec `published-updates` "A cut resumes, within bounds", `network` "Update running at the deadline").

`POST /debug/network-lost {"s":N}` hides the stored network from the `wifi` task: esp-emu cannot take its own away. The
phone on the access point is esp-emu's station, which joins it when it is given the password; new requests then go
through it.

L2 evidence only. Needs NOVA_L2_HTTP=1, NOVA_L2_MQTT=1 and NOVA_L2_SNTP=1, esp32s3 only. Logs in
`artifacts/download-network/`.
"""
import os
import re

import pytest

from download_support import (ENDED, OPENS, RUNS, download_unit, free_heap, images_of_the_site, ready_site, start,
                              times, wait_received)
from join_support import EMU_PSK, EMU_SSID, api, join, wait_outcome
from nvs_support import SECTOR
from ota_chain import (ARTIFACTS, ChainEmu, bad_sha_image, banners, build_suffix, post_json, run_upload, sim_post,
                       wait_confirmed_boot, wait_log)
from test_ap_memory import AP_UP
from test_board_button import CUSTOM_AP_PSK
from test_http import AP_ADDRESS, STATION, http_request, http_request_retry, wait_until
from test_ota import BANNER, _log
from test_reset import chain_unit
from ws_client import WsClient

pytestmark = RUNS
WORKDIR = ARTIFACTS / "download-network"
LOST, BACK = "net: station address lost", r"net: station address 10\.0\.2\.2"


@pytest.fixture(scope="module")
def images():
    return images_of_the_site()


@pytest.fixture(scope="module")
def unit(images):
    """Its access point has the password that esp-emu's station is given."""
    with download_unit(images["a_merged"], WORKDIR, secrets={"ap_psk": CUSTOM_AP_PSK},
                       ap_password=CUSTOM_AP_PSK) as emu:
        yield emu


@pytest.fixture
def site(unit, images):
    with ready_site(unit, images, WORKDIR) as site:
        yield site


def _lose_the_network(unit, seconds: int) -> None:
    status, _, doc = post_json(unit, "/debug/network-lost", {"s": seconds})
    assert (status, doc) == (200, {"network_lost_s": seconds})


def _outage(unit, site, size: int, mark: int) -> tuple[int, int]:
    """Until the restart: (how long the station had no address, when the access point came up after the
    loss or 0), in ms. The connection ended while the station had no address, none opened before it had one again, and
    the download went on from the sector it had not received."""
    text = _log(unit)[mark:]
    text = text[:text.index(BANNER)]
    lost, back = times(text, LOST)[0], times(text, BACK)[-1]
    asked = [first for first, _ in site.ranges]
    again = [b for a, b in zip(asked, asked[1:]) if b == a]
    assert sorted(set(asked)) == list(range(0, size, SECTOR)) and len(again) == len(asked) - len(set(asked)), asked
    ends = [(int(ms), int(at), why) for ms, at, why in ENDED.findall(text)]
    opened = times(text, OPENS)
    print(f"without an address from {lost} to {back} ms, connections ended: {ends}, opened at {opened}")
    assert len([ms for ms, _, _ in ends if lost <= ms < back]) == 1
    # The unit looks at its address once a second (`net::sta_watch_task`): it may have it that long before it says so.
    had_it = back - 1000
    assert not [ms for ms in opened if lost <= ms < had_it]
    # None that the unit did not finish opening either, and one more opening than connections lost.
    assert len(opened) == len(site.connections) == len(ends) + 1 and opened[-1] >= had_it
    return back - lost, next((ms - lost for ms in times(text, re.escape(AP_UP)) if ms > lost), 0)


def test_scenario_page_opened_then_the_network_lost_for_a_while(unit, site, images):
    """One more page is opened during the download, then the connection is cut once: the download goes on. Then the
    station is without its network for 40 s: no access point, and the download goes on from the same sector. The new
    image is installed."""
    boot, mark, size = banners(unit), len(_log(unit)), len(images["site"]["v1.2.0"])
    site.cuts = [300_000]
    start(unit, "v1.2.0")
    wait_received(unit, 100_000)
    stream = WsClient.connect(unit.port, host=STATION)
    assert http_request(unit.port, "GET", "/", timeout=20)[0] == 200
    wait_received(unit, 400_000)
    assert len(site.connections) == 2
    _lose_the_network(unit, 40)
    wait_confirmed_boot(unit, boot, images["build"]["v1.2.0"], timeout_s=240)
    stream.close()
    out_ms, ap_ms = _outage(unit, site, size, mark)
    assert out_ms >= 40_000 and not ap_ms


def test_scenario_network_lost_with_a_phone_on_the_access_point(unit, site, images):
    """The station is without its network for 70 s: the access point starts after 60 s and a phone joins it. The page
    may have no memory until the update ends. The station comes back, and the download completes."""
    boot, mark, size = banners(unit), len(_log(unit)), len(images["site"]["v1.2.1"])
    start(unit, "v1.2.1")
    wait_received(unit, 300_000)
    _lose_the_network(unit, 70)
    wait_log(unit, re.compile("wifi: AP client joined"), mark, timeout_s=120)
    try:
        status = http_request_retry(unit.port, "GET", "/", host=AP_ADDRESS, timeout=10)[0]
    except OSError as e:
        status = repr(e)
    print(f"the page through the access point: {status}")
    wait_confirmed_boot(unit, boot, images["build"]["v1.2.1"], timeout_s=300)
    out_ms, ap_ms = _outage(unit, site, size, mark)
    print(f"access point {ap_ms} ms after the loss")
    assert out_ms >= 70_000 and ap_ms >= 59_000


def test_scenario_network_lost_without_a_phone(images):
    """The same without anyone on the access point: the station tries every 10 s."""
    with download_unit(images["a_merged"], WORKDIR, "alone", secrets={"ap_psk": CUSTOM_AP_PSK}) as unit, \
            ready_site(unit, images, WORKDIR) as site:
        free_heap(unit)  # MQTT is connected
        boot, mark, size = banners(unit), len(_log(unit)), len(images["site"]["v1.2.0"])
        start(unit, "v1.2.0")
        wait_received(unit, 300_000)
        _lose_the_network(unit, 70)
        wait_until(lambda: banners(unit) > boot, timeout_s=240, what="the restart")
        wait_until(lambda: build_suffix(unit) == images["build"]["v1.2.0"], timeout_s=90, what="the new image")
        out_ms, ap_ms = _outage(unit, site, size, mark)
        print(f"access point {ap_ms} ms after the loss")
        assert 70_000 <= out_ms <= 90_000 and ap_ms >= 59_000


@pytest.mark.skipif(os.environ.get("NOVA_L2_AUGMENT") != "1", reason="NOVA_L2_AUGMENT not set")
def test_scenario_update_running_at_the_deadline_of_the_setup_restart(images):
    """A join made on the access point sets a restart, 20 s later here. An update runs at that time: no restart. It
    fails, and Nova asks for its restart within 2 s. The update is a file: with the access point up, the heap of this
    image has no room for a download, and only the rule for both is under test. Its hold is proven, for the smaller
    reserve: the unit has a controller, and a vehicle that waits."""
    workdir = WORKDIR / "setup"
    with chain_unit(images["a_merged"], workdir, nvs_args=("--wifi-ssid", "no-such-net"), access_point=True) as raw:
        there, unit = (raw["port"], raw["host"]), ChainEmu(raw)
        sim_post(unit, "/api/ev/stop_charge")
        wait_until(lambda: api(*there, "GET", "/api/v1/state")[1]["status"]["kind"] == "connected", timeout_s=60,
                   what="a vehicle that waits")
        body = workdir / "b.bin"
        body.write_bytes(images["site"]["v1.2.0"])
        body = bad_sha_image(body, workdir)
        assert api(*there, "POST", "/debug/join-restart-delay", {"s": 20})[0] == 200
        status, doc = join(*there, raw["auth"], EMU_SSID, EMU_PSK)
        assert status == 202, (status, doc)
        wait_outcome(*there, doc["join"])
        result = run_upload(unit, body, raw["auth"]["Authorization"].split()[1], host=raw["host"],
                            extra=("--limit-rate", "40k"))
        result["_thread"].join(timeout=120)
        assert (result["status"], result["code"]) == (422, "invalid_image"), result
        wait_until(lambda: banners(unit) == 2, timeout_s=90, what="the restart")
        text = _log(unit)
        due = times(text, r"wifi: join \d+ joined and stored")[0] + 20_000
        ended, asked = times(text, r"ota: upload refused \(422")[0], times(text, "wifi: setup restart due")[0]
        print(f"restart due at {due} ms, end of the update at {ended} ms, restart asked at {asked} ms")
        assert due + 5000 < ended <= asked <= ended + 2000
        assert "running ota_0" in text[text.rfind("OTA slots"):]
