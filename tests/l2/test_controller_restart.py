"""L2: the restart of the controller (change m3-controller-installer-tools task 3.4 and its safety review, specs
`local-api`, `controller-settings`, `rapi-link`): what is refused, the wait and what is answered during it, a start
that is never seen, a client that leaves, the pages open without the password, and the unattended restart of Nova held
until the controller has started.

One chain unit on the station for the first tests, which run in the order written (Nova is restarted between them: it
ends the 60 s between two controller restarts); one unit on its access point for the last. The controller is the
relay's model with `fr-real on`: no reply to `$FR`, deaf until its `$AB`. The restarts from a failed start are in
test_controller_faults.py. L2 evidence only, as test_controller_settings.py. Logs in `artifacts/controller_restart*/`.
"""
import http.client
import json
import os
import time
from pathlib import Path

import pytest

from controller_support import (CONTROLLER, JSON, RESTART, Background, controller_unit, figures, send_and_hold,
                                upload_refusal)
from join_support import EMU_PSK, EMU_SSID, api, join, wait_outcome
from nvs_support import TEST_PIN
from ota_chain import ChainEmu
from test_http import AP_ADDRESS, http_request, wait_until
from test_ota import curl_upload
from test_reset import CONFIRMED, RESET, _login
from ws_client import WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

NOVA_RESTART = "/api/v1/installer/restart"
ACCESS = "/api/v1/installer/access"
MODE = "/api/v1/commands/mode"
DIODE_OFF = {"diode": False, "confirm": "diode"}
APP_IMAGE = lambda: Path(os.environ["NOVA_L2_IMAGE"].replace(".merged.bin", ".bin"))  # noqa: E731


@pytest.fixture(scope="module")
def unit():
    with controller_unit("controller_restart") as u:
        u.wait_lock_released()
        u.relay("fr-real on")
        u.relay("fr-delay 14")
        yield u


# The boot line of Nova; `test_reset.BANNER` is also in the line of an upload that switched to a Nova image.
BOOT = "__main: nova-esp32 "


def restart_nova(u) -> None:
    banners = u.console().count(BOOT)
    status, code, doc = u.call("POST", NOVA_RESTART, {})
    assert status == 202, (status, code, doc)
    back(u, banners)


def back(u, banners: int) -> None:
    """Nova has restarted: its link up and a new session."""
    wait_until(lambda: u.console().count(BOOT) > banners, timeout_s=120, what="Nova to restart", step_s=0.5)
    wait_until(lambda: u.state()["link"] == "up" and u.state()["status"]["kind"] != "unknown", timeout_s=90,
               what="the link after Nova's restart", step_s=0.5)
    u.auth = _login(u.port, u.host)


def test_scenario_refused_during_a_charge(unit):
    wait_until(lambda: unit.state()["status"]["kind"] == "charging", timeout_s=120, what="the charge", step_s=0.5)
    start = unit.mark()
    assert unit.restart()[:2] == (409, "charge_in_progress")
    assert unit.writes(start) == []


def test_scenario_slow_start(unit):
    """A 14 s start: 200. Meanwhile the state and the event stream answer, and a second write, a restart of Nova, a
    factory reset and an upload, Nova's or not, get 503."""
    unit.unplug()
    unit.wait_controller("01")
    unit.call("POST", "/debug/stats-reset")
    start = unit.mark()
    waiting = Background(unit.restart)
    unit.wait_frame(start, "FR")
    assert unit.state()["link"] in ("up", "down", "resyncing", "connecting")
    stream = WsClient.connect(unit.port, host=unit.host)
    first = stream.recv_json(5)
    stream.close()
    print("during the wait, the stream gave:", first["type"])
    assert unit.put(DIODE_OFF)[:2] == (503, "busy")
    assert unit.call("POST", NOVA_RESTART, {})[:2] == (503, "busy")
    status, _, doc = http_request(unit.port, "POST", RESET, host=unit.host, headers={**JSON, **unit.auth},
                                  body=CONFIRMED, timeout=30)
    assert (status, doc["error"]["code"]) == (503, "busy"), (status, doc)
    for query in ("", "?confirm=foreign-image"):
        answer = upload_refusal(unit, APP_IMAGE(), query)
        assert answer.startswith(b"HTTP/1.1 503") and b'"busy"' in answer, (query, answer)
    assert waiting.thread.is_alive(), "the refusals were made after the restart had ended"
    status, code, doc = waiting.join()
    print(f"restart with a 14 s start: {status} after {waiting.elapsed:.1f} s")
    assert status == 200, (status, code, doc)
    assert 13.5 <= waiting.elapsed <= 22
    assert unit.writes(start) == ["FR"], unit.writes(start)
    figures(unit, "after a controller restart")


def test_scenario_too_soon_and_the_pages(unit):
    """A second restart within 60 s: 409. Without a session: `installer/controller` always 401; the restart
    follows the Firmware page, the display Light and screen, the calibration the Energy counter page."""
    # Until the link has synced again after the restart before, the answer is `link_not_ready`.
    answer = wait_until(lambda: (lambda a: a if a[1] != "link_not_ready" else None)(unit.restart()), timeout_s=20,
                        what="the resync", step_s=0.3)
    assert answer[:2] == (409, "too_soon"), answer
    start = unit.mark()
    protected = [("GET", CONTROLLER, None), ("PUT", CONTROLLER, DIODE_OFF), ("POST", RESTART, {}),
                 ("GET", CONTROLLER + "/display", None), ("PUT", CONTROLLER + "/display", {"display_type": "colour"}),
                 ("GET", CONTROLLER + "/calibration", None),
                 ("PUT", CONTROLLER + "/calibration", {"current_calibration": {"scale": 220, "offset_ma": 0}})]
    for method, path, body in protected:
        assert unit.call(method, path, body, auth=False)[0] == 401, (method, path)
    before = unit.call("GET", "/api/v1/info", auth=False)[2]["open_pages"]

    def open_pages(pages):
        status, code, doc = unit.call("PUT", ACCESS, {"open_pages": pages, "current_pin": TEST_PIN})
        assert status == 200, (status, code, doc)

    open_pages([*before, "firmware", "energy", "display"])
    try:
        assert unit.restart(auth=False)[:2] == (409, "too_soon"), "an open Firmware page: processed"
        for method, path, body in protected[3:]:
            assert unit.call(method, path, body, auth=False)[0] == 200, (method, path)
        for method, path, body in protected[:2]:
            assert unit.call(method, path, body, auth=False)[0] == 401, (method, path)
    finally:
        open_pages(before)
    assert unit.writes(start) == [], unit.writes(start)


def test_scenario_start_never_seen(unit):
    """`$FR` never reaches the controller: 504 after about 20 s on a connection still open, never sent again. Off from
    another client is served meanwhile, with four event streams open."""
    restart_nova(unit)
    unit.relay("lose-fr")
    streams = [WsClient.connect(unit.port, host=unit.host) for _ in range(4)]
    try:
        for s in streams:
            s.recv_json(5)
        start = unit.mark()
        waiting = Background(unit.restart)
        unit.wait_frame(start, "FR")
        began = time.monotonic()
        unit.mode("off")
        print(f"Off during the wait, four streams open: 200 after {time.monotonic() - began:.2f} s")
        status, code, doc = waiting.join()
        print(f"restart never seen: {status} {code} after {waiting.elapsed:.1f} s")
        assert (status, code) == (504, "outcome_unknown"), (status, code, doc)
        # 20 s on the unit's clock, which can run a few percent fast on esp-emu (19.47 s measured in the nightly).
        assert 19 <= waiting.elapsed <= 24
        assert unit.writes(start) == ["FR"], unit.writes(start)
    finally:
        for s in streams:
            s.close()
    unit.mode("normal")


def test_scenario_client_gone(unit):
    """The client leaves during the wait: `$FR` sent once, a second write gets 503, and once the controller has
    started the slot is free."""
    restart_nova(unit)
    unit.settle()
    start, console = unit.mark(), unit.console_mark()
    held = send_and_hold(unit, RESTART)
    unit.wait_frame(start, "FR")
    held.close()
    assert unit.put(DIODE_OFF)[:2] == (503, "busy")
    wait_until(lambda: "RX $AB" in unit.console(console), timeout_s=25, what="the controller's $AB", step_s=0.3)
    answer = wait_until(lambda: (lambda a: a if a[0] == 200 else None)(unit.put({"diode": True})), timeout_s=15,
                        what="the slot free", step_s=0.5)
    assert answer[2]["diode"]["value"] is True
    assert unit.writes(start) == ["FR"], unit.writes(start)


def test_scenario_accepted_afterwards(unit):
    """After a controller restart, an upload is accepted, then a factory reset."""
    unit.unplug()
    banners = unit.console().count(BOOT)
    token = unit.auth["Authorization"].removeprefix("Bearer ")
    r = curl_upload(ChainEmu(unit.raw), APP_IMAGE(), unit.raw["workdir"], token=token)
    assert r["status"] == 202, r
    back(unit, banners)
    def reset():
        status, _, doc = http_request(unit.port, "POST", RESET, host=unit.host, headers={**JSON, **unit.auth},
                                      body=CONFIRMED, timeout=40)
        assert status in (202, 503), (status, doc)
        return status == 202

    # The new image is confirmed only a while after its boot: 503 until then.
    wait_until(reset, timeout_s=90, what="the factory reset accepted", step_s=2)


def test_scenario_access_point_and_unattended_restart():
    """On the access point (three connections): the waiting restart holds one, an event stream one; Off from another
    client is served on the third, at worst on a retry. The unattended restart after a setup join, due during the
    wait, is held and happens after the controller's `$AB`, and the restart of the controller is answered."""
    with controller_unit("controller_restart_ap", access_point=True) as u:
        u.wait_lock_released()
        u.unplug()
        u.wait_controller("01")
        u.relay("fr-real on")
        u.relay("fr-delay 14")
        status, doc = api(u.port, u.host, "POST", "/debug/join-restart-delay", {"s": 10}, u.auth)
        assert status == 200, (status, doc)
        status, doc = join(u.port, u.host, u.auth, EMU_SSID, EMU_PSK)
        assert status == 202, (status, doc)
        samples, _ = wait_outcome(u.port, u.host, doc["join"])
        assert samples[-1][1]["state"] == "joined", samples[-1]
        banners, console = u.console().count(BOOT), u.console_mark()
        stream = WsClient.connect(u.port, host=AP_ADDRESS)
        stream.recv_json(5)
        start = u.mark()
        waiting = Background(u.restart)
        u.wait_frame(start, "FR")
        refused, tries, worst = 0, 5, 0.0
        for _ in range(tries):
            began = time.monotonic()
            while True:
                try:
                    status, _, doc = http_request(u.port, "POST", MODE, host=u.host, headers=JSON,
                                                  body=json.dumps({"mode": "off"}).encode(), timeout=10)
                    break
                except (ConnectionError, http.client.RemoteDisconnected):
                    refused += 1
                    assert time.monotonic() - began < 5, "no retry within 5 s was served"
                    time.sleep(0.5)
            assert status == 200, (status, doc)
            worst = max(worst, time.monotonic() - began)
        print(f"access point, one stream and one waiting request: {tries} Off requests, {refused} connections refused, "
              f"the longest {worst:.2f} s")
        assert u.writes(start) == ["FR"], u.writes(start)
        stream.close()
        status, code, doc = waiting.join()
        assert status == 200, (status, code, doc)
        print(f"the controller restart was answered 200 after {waiting.elapsed:.1f} s")
        wait_until(lambda: u.console().count(BOOT) > banners, timeout_s=90, what="Nova to restart", step_s=0.5)
        log = u.console(console)
        before = log[:log.find(BOOT)]
        due, hold, ab = (before.find(line) for line in
                         ("wifi: setup restart due", "restart: held while the controller restarts", "RX $AB"))
        assert 0 <= due < hold < ab, (due, hold, ab, before[-2000:])
        assert before.count("restarting") >= 1 and before.rfind("restarting") > ab, before[-2000:]
