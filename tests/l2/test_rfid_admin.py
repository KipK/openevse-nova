"""L2: the access page's routes and the local feedback (change `m4-rfid`, tasks 3.3, 3.4, 3.6 and 4.1; specs
`local-api`, `api-auth`, `controller-display`, `status-led`): an addition from two pages, its ends, the guard, the
unknown badge on the state, the display and the LEDs, and no identity anywhere public. A unit of its own per test.

L2 evidence only: the display and the LEDs are what the test image says it would write (console lines).
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1, esp32s3 only.
"""
import json
import os
import time

import pytest

from console_support import api, emu_log, login, relay_len, sim, state
from rfid_support import (ACCESS, ADDITION_LINE, BADGE_A, BADGE_B, CANCEL, CLEAR_MS, NAMES, NEW, REMOVE, SCAN, UNKNOWN,
                          UNKNOWN_LINE, access,
                          assert_console_private, assert_no_identity, assert_nothing_starts, charge, console_lines,
                          document, guest_ms, guest_sleep, installer, present, public_state, reader, rfid_unit, stop,
                          wait_access)
from test_http import STATION, http_request, wait_until
from ws_client import WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

LED, DISPLAY = "/api/v1/installer/led", "/api/v1/installer/display-text"


def _scan(unit, name: str) -> tuple[int, dict]:
    return installer(unit, "POST", SCAN, {"name": name})


def _wait_result(unit, result: str, timeout_s: float = 60) -> dict:
    def done():
        doc = document(unit)
        return doc if not doc["scan"]["waiting"] and doc["scan"]["result"] == result else None

    return wait_until(done, timeout_s=timeout_s, what=f"the addition {result}", step_s=0.3)


def _stream(client: WsClient, seconds: float) -> list[str]:
    """Every message of the event stream for `seconds`."""
    seen, deadline = [], time.monotonic() + seconds
    while (left := deadline - time.monotonic()) > 0:
        try:
            seen.append(json.dumps(client.recv_json(timeout=left)))
        except TimeoutError:
            break
    return seen


def test_scenario_an_addition_from_two_pages(request):
    """One page waits, a second is refused and may cancel; a known badge ends the wait as known; a new one is stored
    under the name, and neither that presentation nor the wait operates the charger. Numbers and names reach neither
    the public state, nor the event stream, nor the console."""
    with rfid_unit(request.node.name, "required") as unit:
        first, second = unit["auth"], login(unit)
        client = WsClient.connect(unit["port"], host=STATION)
        start = relay_len(unit)
        try:
            unit["auth"] = first
            status, doc = _scan(unit, "Cy")
            assert status == 200 and doc["scan"]["waiting"] and doc["scan"]["left_s"] <= 60, (status, doc)
            unit["auth"] = second
            status, doc = _scan(unit, "Dee")
            assert (status, doc["error"]["code"]) == (409, "scan_running"), (status, doc)
            status, doc = installer(unit, "POST", CANCEL, {})
            assert status == 200 and doc["scan"] == {"waiting": False, "left_s": None, "result": "cancelled"}, doc

            assert _scan(unit, "Cy")[0] == 200
            present(unit, BADGE_A, ADDITION_LINE)
            _wait_result(unit, "already_known")

            unit["auth"] = first
            assert _scan(unit, "Cy")[0] == 200
            present(unit, NEW, ADDITION_LINE)
            doc = _wait_result(unit, "added")
            assert doc["badges"] == [*NAMES, "Cy"], doc
            assert_no_identity(json.dumps(doc), ())
            assert_nothing_starts(unit, start, 4000)

            charge(unit, NEW)
            stop(unit, NEW)
            seen = _stream(client, 5)
        finally:
            client.close()
        assert any('"rfid": "granted"' in m for m in seen), "the stream showed no permission: nothing tested"
        names = (*NAMES, "Cy")
        assert_no_identity("\n".join(seen), names)
        assert_no_identity(public_state(unit), names)
        assert_console_private(unit, names)


def test_scenario_an_addition_ends_by_itself(request):
    """Nobody comes: expired after 60 s, and the badge presented then is an unknown one. A reader that fails ends the
    wait, and a new one is refused until it works."""
    with rfid_unit(request.node.name, "required") as unit:
        assert _scan(unit, "Cy")[0] == 200
        guest_sleep(unit, 61_000)
        _wait_result(unit, "expired", 10)
        present(unit, NEW)  # an ordinary unknown tap: the line says `known: false`
        assert document(unit)["badges"] == list(NAMES)

        reader(unit)
        assert _scan(unit, "Cy")[0] == 200
        reader(unit, mode="failed")
        _wait_result(unit, "failed", 90)
        status, doc = _scan(unit, "Cy")
        assert (status, doc["error"]["code"]) == (409, "reader_unavailable"), (status, doc)
        assert document(unit)["reader_ok"] is False
        wait_access(unit, "reader_error", 10)
        reader(unit)
        wait_access(unit, "waiting")
        assert document(unit)["badges"] == list(NAMES)


def test_scenario_the_routes_are_guarded_and_keep_a_badge(request):
    """Every route needs a session. A removed badge is unknown from then on; the last one stays while one is required,
    and protection cannot be turned on without one."""
    with rfid_unit(request.node.name, "required") as unit:
        for method, path, body in (("GET", ACCESS, None), ("PUT", ACCESS, {"required": False, "remote_start": False}),
                                   ("POST", REMOVE, {"name": NAMES[0]}), ("POST", SCAN, {"name": "Cy"}),
                                   ("POST", CANCEL, {})):
            status, _, doc = http_request(unit["port"], method, path, headers={"Content-Type": "application/json"},
                                          body=b"" if body is None else json.dumps(body).encode(), timeout=30)
            assert status == 401, (method, path, status, doc)

        status, doc = installer(unit, "POST", REMOVE, {"name": NAMES[1]})
        assert status == 200 and doc["badges"] == [NAMES[0]], (status, doc)
        present(unit, BADGE_B, "rfid: badge presented, known: false")
        status, doc = installer(unit, "POST", REMOVE, {"name": NAMES[0]})
        assert (status, doc["error"]["code"]) == (409, "badge_required"), (status, doc)

        status, doc = installer(unit, "PUT", ACCESS, {"required": False, "remote_start": False})
        assert status == 200 and doc["required"] is False, (status, doc)
        wait_access(unit, "off")
        assert installer(unit, "POST", REMOVE, {"name": NAMES[0]})[0] == 200
        status, doc = installer(unit, "PUT", ACCESS, {"required": True, "remote_start": False})
        assert (status, doc["error"]["code"]) == (409, "badge_required"), (status, doc)


def test_scenario_an_unknown_badge_shows_and_wakes(request):
    """The prompt on the controller's display, an addition followed on it, an unknown badge for 5 s on the state and
    the display, then the prompt; a presentation brings the resting LEDs back to their brightness, once for a badge
    held there."""
    with rfid_unit(request.node.name, "required") as unit:
        body = {"display_text": "en", "off_at_rest": False}
        assert api(unit, "PUT", DISPLAY, body, session=True, timeout=30) == (200, body)
        led = {"brightness_pct": 40, "rest_brightness_pct": 0, "rest_delay_s": 10}
        assert api(unit, "PUT", LED, led, session=True, timeout=30) == (200, led)

        def screens():
            return console_lines(unit, r'screen: nova colour=\S+ "[^"]*"')

        wait_until(lambda: screens() and "Tap badge" in screens()[-1][1], timeout_s=60, what="the prompt", step_s=0.3)
        wait_until(lambda: console_lines(unit, r"led: colour=.* brightness=0\b"), timeout_s=120,
                   what="the LEDs at rest", step_s=0.5)

        # An addition while they rest: the display follows it, then the prompt again.
        def last_screen(text):
            return lambda: f'"{text}"' in screens()[-1][1]

        assert _scan(unit, "Cy")[0] == 200
        wait_until(last_screen("Tap new badge"), timeout_s=10, what="the wait for the badge", step_s=0.2)
        present(unit, BADGE_A, ADDITION_LINE)
        wait_until(last_screen("Already stored"), timeout_s=10, what="a badge stored before", step_s=0.2)
        assert _scan(unit, "Cy")[0] == 200
        present(unit, NEW, ADDITION_LINE)
        wait_until(last_screen("Badge added"), timeout_s=10, what="the badge added", step_s=0.2)
        wait_until(last_screen("Tap badge"), timeout_s=20, what="the prompt after the addition", step_s=0.2)

        reader(unit)
        guest_sleep(unit, CLEAR_MS)
        since = guest_ms(unit)
        reader(unit, UNKNOWN)
        wait_access(unit, "unknown_badge", 5)
        wait_until(lambda: "Unknown badge" in screens()[-1][1], timeout_s=10, what="the unknown badge line",
                   step_s=0.2)

        def woken():
            return [ms for ms, _ in console_lines(unit, r"led: colour=.* brightness=40\b") if ms >= since]

        wait_until(woken, timeout_s=10, what="the LEDs woken", step_s=0.2)
        assert woken()[0] - since <= 2000, (since, woken())
        wait_access(unit, "waiting", 20)
        assert 4500 <= guest_ms(unit) - since, "the unknown badge showed for less than 5 s"
        wait_until(lambda: "Tap badge" in screens()[-1][1], timeout_s=10, what="the prompt again", step_s=0.2)
        # Held there: it rests again, and does not wake a second time.
        def rested():
            return [ms for ms, _ in console_lines(unit, r"led: colour=.* brightness=0\b") if ms > woken()[0]]

        wait_until(rested, timeout_s=60, what="the LEDs at rest again, the badge still there", step_s=0.5)
        guest_sleep(unit, 5000)
        assert len(woken()) == 1, woken()
        assert access(unit) == "waiting" and state(unit)["status"]["kind"] != "charging"

        # A known badge within the 5 s of an unknown one: the unknown one is forgotten at once, so ending the
        # permission just after does not show it again. The badge's removal ends it: a third tap would come too late.
        present(unit, UNKNOWN)
        refused_at = console_lines(unit, UNKNOWN_LINE)[-1][0]
        wait_access(unit, "unknown_badge", 5)
        present(unit, BADGE_A)
        wait_access(unit, "granted", 5)
        wait_until(lambda: "Unknown badge" not in screens()[-1][1], timeout_s=5, what="another line", step_s=0.1)
        assert installer(unit, "POST", REMOVE, {"name": NAMES[0]})[0] == 200
        wait_access(unit, "waiting", 10)
        assert guest_ms(unit) - refused_at < 5000, "judged after the unknown badge's own 5 s: nothing tested"

        # Access free: a badge wakes nothing. No vehicle, so that nothing else changes meanwhile.
        sim(unit, "/api/ev/disconnect")
        status, doc = installer(unit, "PUT", ACCESS, {"required": False, "remote_start": False})
        assert status == 200, (status, doc)
        wait_access(unit, "off")
        wait_until(lambda: state(unit)["status"]["kind"] == "disconnected", timeout_s=90, what="no vehicle")
        guest_sleep(unit, 12_000)
        wait_until(lambda: "brightness=0" in console_lines(unit, r"led: colour=.* brightness=\d+")[-1][1], timeout_s=60,
                   what="the LEDs at rest, access free", step_s=0.5)
        since = guest_ms(unit)
        present(unit, UNKNOWN)
        present(unit, BADGE_B)
        guest_sleep(unit, 3000)
        assert not woken(), woken()
        assert_console_private(unit, (*NAMES, "Cy"))
