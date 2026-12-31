"""L2: the memory of the access point's services (change `m6-ap-memory`, spec `firmware-runtime`): the three HTTP
connections, the DHCP server and the name server take a heap block while the access point runs and give it back when
it has stopped and their current request has ended. No memory is kept for them.

The unit is a claimed one whose stored network is esp-emu's `myssid`, with its own access-point password, and the
access point is started from the board's button (`POST /debug/button`, `/debug/ap-window`; `test_board_button.py`):
beside a connected station, which is the one way esp-emu allows an access point to start and stop again in a run.
"Station connected" is therefore read at the end of the access from the board: the services see the same thing, the
access point going off. When esp-emu's station is given the password it joins the access point and new `hostfwd`
connections go through it (they go back to the firmware's station once the access point is off); given the default
password it never joins and every request goes through the station. The name server cannot be reached through the
access point at L2 (L1 `api::captive`, L3).

`/debug/stats` `ap.held` and `ap.total` are the bytes of the blocks held and of the four blocks. Heap figures are those
of a request in flight (its own buffers are held), comparable with one another. Switched on by NOVA_L2_NETWORK=1,
esp32s3 only; emulated radio and heap, L2 evidence only. Logs and `figures.json` in `artifacts/ap-memory/`.
"""
import http.client
import json
import os
import shutil
import socket
import time
from pathlib import Path

import pytest

from mqtt_support import MQTT, Broker, nvs_args
from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_board_button import (ADDRESS, AP_UP, CUSTOM_AP_PSK, DEFAULT_AP_PSK, ESP_EMU_PSK, OPENED, STATION_ONLY,
                               Unit, booted, _no_restart)
from test_http import AP_ADDRESS, STATION, Emu, chip, http_request, image, wait_until  # noqa: F401
from test_network import _assert_no_secret
from ws_client import Closed, HandshakeRefused, WsClient

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_NETWORK") != "1", reason="NOVA_L2_NETWORK not set")

NO_MEMORY = "ap: no memory for a "
RELEASED = "hooks: heap released"
HEAP_FLOOR = 32_768
# What the short heap is under the floor: the hook's own request gives about 5.6 KB back once answered, and no block
# may fit even then.
SHORT_BY = 8_192
# The gain the spec asks for with the access point off.
MIN_GAIN = 14_000
CYCLE_TOLERANCE = 512
FIGURES: dict = {}


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "ap-memory"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    yield base
    (base / "figures.json").write_text(json.dumps(FIGURES, indent=1) + "\n")


def _stats(unit: Unit) -> dict:
    status, _, doc = unit.request("GET", "/debug/stats")
    assert status == 200, (status, doc)
    return doc


def _held(unit: Unit, want, *, timeout_s: float = 10, what: str) -> dict:
    """The first `/debug/stats` whose `ap` satisfies `want(held, total)`."""
    def check():
        doc = _stats(unit)
        return doc if want(doc["ap"]["held"], doc["ap"]["total"]) else None

    return wait_until(check, timeout_s=timeout_s, step_s=0.3, what=what)


def _all(held: int, total: int) -> bool:
    return held == total


def _none(held: int, total: int) -> bool:
    return held == 0


def _rest_free(unit: Unit, settle_s: float = 6) -> int:
    """The free heap once the connections just closed have given their buffers back: the best of three reads."""
    time.sleep(settle_s)
    free = []
    for _ in range(3):
        free.append(_stats(unit)["heap"]["free"])
        time.sleep(2)
    return max(free)


def _through_the_access_point(unit: Unit) -> None:
    """Until esp-emu's station has joined the access point and got its lease: the requests go through it."""
    def check():
        status, _, _ = unit.request("GET", "/api/v1/info")
        return status == 200 and unit.host == AP_ADDRESS

    wait_until(check, timeout_s=60, what="a request through the access point")


def _stream(unit: Unit) -> WsClient:
    deadline = time.monotonic() + 15
    while True:
        try:
            client = WsClient.connect(unit.emu.port, host=unit.host)
            assert client.recv_json(timeout=10)["type"] == "state"
            return client
        except (ConnectionError, Closed, HandshakeRefused, OSError):
            assert time.monotonic() < deadline, "no event stream"
            time.sleep(0.5)


def _three_at_once(unit: Unit) -> None:
    """Three connections of the access point held open together, each with half a request, then all completed: with
    only two connection tasks listening the third would be reset."""
    socks = []
    try:
        for _ in range(3):
            sock = socket.create_connection(("127.0.0.1", unit.emu.port), timeout=15)
            sock.sendall(b"GET /api/v1/info HTTP/1.1\r\n")
            socks.append(sock)
            time.sleep(0.3)
        for sock in socks:
            sock.sendall(f"Host: {AP_ADDRESS}\r\nConnection: close\r\n\r\n".encode())
        for n, sock in enumerate(socks):
            answer = sock.recv(64)
            assert answer.startswith(b"HTTP/1.1 200"), (n, answer)
    finally:
        for sock in socks:
            sock.close()


def test_scenario_station_connected(image, chip, workdir):
    """A unit on its station holds nothing for the access point; while that runs the four blocks are held; within 5 s of
    its stop they are not, and the free heap is at least 14,000 B above the same unit with the access point on. The
    release image has no hook route to read this from (`test_hooks.py`)."""
    with booted(chip, image, workdir, "station-connected", emu_station_psk=DEFAULT_AP_PSK) as unit:
        start = _stats(unit)
        assert start["ap"]["held"] == 0 and start["ap"]["total"] >= MIN_GAIN, start["ap"]
        unit.window(30)
        unit.press(3_000)
        up = unit.seen(AP_UP)
        on = _held(unit, _all, what="the four blocks held")
        assert on["uptime_ms"] - up <= 5_000, "the access point's services took over 5 s"
        on_free = _rest_free(unit, 3)
        closed = unit.seen(STATION_ONLY, 2, timeout_s=60)
        off = _held(unit, _none, what="every block given back")
        assert off["uptime_ms"] - closed <= 5_000, "the blocks were kept over 5 s"
        off_free = _rest_free(unit)
        FIGURES["station_connected"] = {"blocks": on["ap"]["total"], "free_never_started": start["heap"]["free"],
                                        "free_access_point_on": on_free, "free_access_point_off": off_free,
                                        "min_free": off["heap"]["min_free"]}
        assert off_free - on_free >= MIN_GAIN, FIGURES["station_connected"]
        assert not unit.times(NO_MEMORY)
        _no_restart(unit)


def test_scenario_repeated_starts_and_stops(image, chip, workdir):
    """Ten starts and stops: each start gets its four blocks at the first try, and the free heap with the access point
    off stays within 512 B of its value after the first stop."""
    with booted(chip, image, workdir, "cycles", emu_station_psk=DEFAULT_AP_PSK) as unit:
        unit.window(8)
        free = []
        for n in range(1, 11):
            unit.press(3_000)
            unit.seen(AP_UP, n)
            _held(unit, _all, what=f"the four blocks held, start {n}")
            unit.seen(STATION_ONLY, n + 1)
            _held(unit, _none, what=f"every block given back, stop {n}")
            free.append(_rest_free(unit))
        FIGURES["cycles_free"] = free
        assert all(abs(f - free[0]) <= CYCLE_TOLERANCE for f in free), free
        assert not unit.times(NO_MEMORY)
        _no_restart(unit)


def test_scenario_request_in_progress(image, chip, workdir):
    """The access point stops while an event stream opened through it is served: the DHCP and name servers and the two
    idle connections give their blocks back at once, the third keeps its own until the stream has ended by its own
    write deadline, within 60 s."""
    with booted(chip, image, workdir, "in-progress") as unit:
        unit.window(30)
        unit.press(3_000)
        unit.seen(AP_UP)
        _through_the_access_point(unit)
        stream = _stream(unit)
        try:
            closed = unit.seen(STATION_ONLY, 2, timeout_s=60)
            kept = _held(unit, lambda held, total: 0 < held < total // 2, what="one block kept, the others given back")
            assert kept["ws"]["clients"] == 1, kept["ws"]
            ended = unit.seen("ws 0: closed", timeout_s=60)
            assert ended >= closed, "the stream ended before the access point stopped"
            done = _held(unit, _none, timeout_s=60, what="the last block given back")
            FIGURES["in_progress"] = {"kept_b": kept["ap"]["held"], "stream_ended_after_ms": ended - closed,
                                      "all_given_back_after_ms": done["uptime_ms"] - closed}
            assert done["uptime_ms"] - closed <= 60_000
            assert kept["uptime_ms"] <= ended, "the block was read as kept after the stream had ended"
        finally:
            stream.close()
        _no_restart(unit)


def test_scenario_stopped_then_started_at_once(image, chip, workdir):
    """The access point stops and starts again while one of its connections is still open: the other three services take
    their blocks again, the open one goes on with its own, and once it has ended three connections are served at once."""
    window_s = 20
    with booted(chip, image, workdir, "at-once") as unit:
        unit.window(window_s)
        unit.press(3_000)
        opened = unit.seen(OPENED)
        unit.seen(AP_UP)
        _through_the_access_point(unit)
        stream = _stream(unit)
        try:
            # A second press whose release falls just after the end of the access, on the device's clock.
            now = _stats(unit)["uptime_ms"]
            time.sleep(max(opened + window_s * 1000 - 2_700 - now, 0) / 1000)
            unit.press(3_000)
            closed = unit.seen(STATION_ONLY, 2)
            again = unit.seen(AP_UP, 2)
            ends = unit.times("ws 0: closed")
            assert not ends or ends[0] > again, f"the stream ended at {ends[0]} ms, before the restart at {again} ms"
            FIGURES["at_once"] = {"off_for_ms": again - closed}
        finally:
            stream.close()
        unit.seen("ws 0: closed", timeout_s=60)
        _through_the_access_point(unit)
        _held(unit, _all, what="the four blocks held again")
        _three_at_once(unit)
        assert not unit.times(NO_MEMORY)
        _no_restart(unit)


def test_scenario_memory_short_at_the_start(image, chip, workdir):
    """The access point starts with less free heap than its services need: nothing resets, a client's request is refused
    at that level, and within 2 s of the release every service holds its block; then a request goes through it."""
    hold_ms = 15_000
    with booted(chip, image, workdir, "short") as unit:
        unit.window(120)
        unit.press(3_000)
        status, _, doc = unit.request("POST", "/debug/heap-leave",
                                      body=json.dumps({"bytes": HEAP_FLOOR - SHORT_BY, "ms": hold_ms}).encode())
        assert status == 200 and doc["held"] > 0, (status, doc)
        # A request is refused at that level (asked on the station, before the access point starts).
        with pytest.raises((OSError, http.client.HTTPException)):
            http_request(unit.emu.port, "GET", "/api/v1/info", host=STATION, timeout=3)
        unit.seen("no memory for a request buffer", timeout_s=2)
        assert not unit.times(AP_UP), "the access point started before the request was refused"
        up = unit.seen(AP_UP)
        refused = unit.seen(NO_MEMORY, timeout_s=5)
        released = unit.seen(RELEASED, timeout_s=hold_ms / 1000 + 10)
        assert released - up >= 5_000, "the memory was short for too little time to show anything"
        served = _held(unit, _all, what="every service holds its block")
        assert served["uptime_ms"] - released <= 2_000, served["uptime_ms"] - released
        _through_the_access_point(unit)
        FIGURES["short"] = {"refused_after_ms": refused - up, "short_for_ms": released - up,
                            "held_after_release_ms": served["uptime_ms"] - released}
        assert len(unit.times(NO_MEMORY)) == 1, "one warning, of the DHCP server: HTTP waits for it"
        _no_restart(unit)


def _page(unit: Unit) -> None:
    """The setup page, through the access point: the station of esp-emu has joined it and got its address."""
    status, headers, _ = unit.request("GET", "/", auth=False)
    assert (status, unit.host) == (200, AP_ADDRESS), (status, unit.host, headers)
    assert headers.get("content-type", headers.get("Content-Type", "")).startswith("text/html"), headers


def test_scenario_network_lost(image, chip, workdir):
    """The stored network is not there: the access point starts after 60 s, gets every service at once, and a phone that
    joins it gets an address and the page."""
    nvs = nova_nvs_image(workdir, "lost", ["--wifi-ssid", "no-such-net", "--sntp-server", ""],
                         secrets={"wifi_psk": "owner-net-pw-9Q"})
    emu = Emu(chip, copy_with_nvs(image, workdir, "lost", nvs), workdir / "lost.log", ap_password=DEFAULT_AP_PSK,
              timeout_s=300)
    unit = Unit(emu)
    unit.host = AP_ADDRESS
    try:
        up = unit.seen(AP_UP, timeout_s=150)
        assert up >= 59_000, up
        _through_the_access_point(unit)
        held = _held(unit, _all, what="every service holds its block")
        _page(unit)
        assert not unit.times(NO_MEMORY)
        _no_restart(unit)
        FIGURES["network_lost"] = {"ap_up_ms": up, "free": held["heap"]["free"], "min_free": held["heap"]["min_free"]}
    finally:
        emu.stop()


@pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set")
def test_scenario_beside_a_connected_station(image, chip, workdir):
    """The access point starts from the board button while MQTT is connected and two pages hold their event streams
    on the station: every service gets its block, and a phone that joins it gets an address and the page. The streams
    live on in esp-emu; on a board the radio restarts and they should come back by themselves (L3, task 3.1)."""
    with Broker() as broker:
        args, secrets = nvs_args(broker)
        nvs = nova_nvs_image(workdir, "beside",
                             ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "", *args],
                             secrets={"ap_psk": CUSTOM_AP_PSK, **secrets})
        emu = Emu(chip, copy_with_nvs(image, workdir, "beside", nvs), workdir / "beside.log",
                  ap_password=CUSTOM_AP_PSK, timeout_s=600)
        unit = Unit(emu)
        streams: list[WsClient] = []
        try:
            unit.seen(ADDRESS, timeout_s=90)
            status, _, doc = unit.request("POST", "/api/v1/auth/login", body=json.dumps({"pin": TEST_PIN}).encode(),
                                          auth=False, timeout=60)
            assert status == 200, (status, doc)
            unit.auth = {"Authorization": f"Bearer {doc['token']}"}

            def connected():
                status, _, doc = unit.request("GET", MQTT)
                return status == 200 and doc["status"]["state"] == "connected"

            wait_until(connected, timeout_s=90, what="MQTT connected")
            streams += [_stream(unit), _stream(unit)]
            unit.window(40)
            unit.press(3_000)
            up = unit.seen(AP_UP)
            _through_the_access_point(unit)
            served = _held(unit, _all, what="every service holds its block")
            _page(unit)
            assert served["ws"]["clients"] == 2, served["ws"]
            assert connected(), "MQTT is still connected"
            assert not unit.times(NO_MEMORY)
            _no_restart(unit)
            # The low-water mark once the page was loaded through the access point too.
            low = _stats(unit)["heap"]["min_free"]
            assert low >= HEAP_FLOOR, low
            FIGURES["beside"] = {"held_after_ms": served["uptime_ms"] - up, "free": served["heap"]["free"],
                                 "min_free": low}
        finally:
            for stream in streams:
                stream.close()
            _assert_no_secret(emu.stop(), CUSTOM_AP_PSK, ESP_EMU_PSK)
