"""L2: which handler of firmware/esp32 answers each API route (change `http-route-table`, design D5), on a claimed `nvs`
image booted in esp-emu alone: no controller, so the commands and the console answer what they answer without one.

- `test_the_tables_name_every_route`: the tables below against those of `crates/api/tests/http_routes.rs`, which has the
  order of the refusals and every wrong request (L1); here only what the firmware does with a routed call.
- `test_no_session_no_installer_route`: without a session every route that needs one is 401, before its body is read.
- `test_a_malformed_body_is_refused_by_every_write`: with a session, every body is read (400).
- `test_every_read_gives_its_own_document`, `test_every_write_reaches_its_handler`: each route with a good request. The
  answers differ from each other, so that two handlers exchanged in the firmware are seen: a read has a field that no other
  document has, a write is told by its answer or by what it changed. Which user command each command route stands for is L1
  (`crates/api/tests/handlers/commands.rs`): pause, stop-boost and clear-temporary-limit answer the same here.
- `test_a_report_takes_the_input_token_and_no_other`: the two routes of the readings.
- `test_an_upgrade_is_taken_on_the_event_stream_only`, then a logout.
- The pages that may be open (change `m3-settings-by-subject`, task 3.3): the `test_scenario_*` tests. Which pages open
  a route is read from `crates/api/src/route/access_tests.rs`.
- `test_restart_is_accepted_then_done`, the last on the station unit.
- `test_scenario_open_page_through_the_access_point_and_a_lost_system_record`: a second unit, unclaimed, whose system
  record is damaged: no network is stored, so it is reached over its access point.

The tests share one station unit and run in file order. The stack and heap after the paths of the pages are printed
(`-rA`). Logs in `artifacts/api-routes/`. Switched on by
NOVA_L2_HTTP=1, esp32s3 only (as `test_http.py`). The emulated chain only, never hardware.
"""
import json
import os
import re
import shutil
import threading
import time
from pathlib import Path

import pytest

from mqtt_support import STACK_BOUND
from nvs_support import REPO, TEST_PIN, copy_with_nvs, damage_last_item, nova_nvs_image
from test_http import (AP_ADDRESS, DEFAULT_AP_PSK, HOSTNAME, SMUGGLED, STATION, Emu, _info_ok, chip,  # noqa: F401
                       http_request, http_request_retry, image, raw_exchange, wait_until)
from ws_client import WsClient

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

API = "/api/v1/"
WRONG_PIN = "000000"
FIRMWARE = "installer/firmware"
DOWNLOAD = "installer/firmware/download"
CERTIFICATE = "installer/mqtt/certificate"
NO_SESSION = (401, "unauthorized")
# The pages that can be open, in the order `info` names them (design D1).
PAGES = ("schedule", "solar", "shedding", "vehicle", "network", "mqtt", "measurements", "energy", "firmware",
         "display")

# Every GET: a field that only its document has.
READS = {
    "state": "closed_gates",
    "info": "api_version",
    "history": "charge_time_s",
    "schedule": "slots",
    "installer/limits": "phases_defaulted",
    "installer/energy": "import_allowed",
    "installer/system": "wifi_psk_set",
    "installer/voltage": "nominal_voltage_mv",
    "installer/host-names": "extra_host_names",
    "installer/mqtt": "base_topic",
    "installer/measurements": "grid_power_topic",
    "installer/vehicle": "soc_topic",
    "installer/wake": "wake_vehicle",
    "installer/shedding": "fallback",
    "installer/solar": "hold_s",
    "installer/controller": "cable_detection",
    "installer/controller/calibration": "current_calibration",
    "installer/controller/display": "display_type",
    "installer/led": "rest_delay_s",
    "installer/display-text": "display_text",
    "installer/rfid": "record_ok",
    "installer/input-token": "configured",
}

ANY = object()  # a field that must be there, whatever its value

SCHEDULE = {"enabled": False, "slots": [], "sun_outside": False, "goal_wh": 9000, "random_start_min": 0, "time_zone": None}
SYSTEM = {"hostname": HOSTNAME, "sntp_server": ""}
VOLTAGE = {"nominal_voltage_mv": 231_000}
HOST_NAMES = {"extra_host_names": ["nova.lan"]}
MQTT = {"enabled": False, "host": "", "port": 1884, "protocol": "5", "client_id": "", "user": "", "base_topic": "nova/x"}
MEASUREMENTS = {"grid_power_topic": "meter/power", "grid_current_l1_topic": "", "grid_current_l2_topic": "",
                "grid_current_l3_topic": "", "grid_voltage_topic": ""}
VEHICLE = {"soc_topic": "car/soc", "range_topic": "", "range_unit": "km", "charge_time_left_topic": "",
           "charge_limit_topic": ""}
WAKE = {"wake_vehicle": True, "short_charge": False, "manual_start": False}
SHEDDING = {"enabled": False, "power_limit_w": None, "current_limit_ma": None, "refresh_delay_s": 91, "fallback": "stop",
            "rise_filter_s": 61}
LED = {"brightness_pct": 55, "rest_brightness_pct": 5, "rest_delay_s": 30}
DISPLAY_TEXT = {"display_text": "fr", "off_at_rest": False}
SOLAR = {"enabled": False, "reference": "grid", "accepted_grid_power_w": 0, "hold_s": 301, "battery": "none",
         "refresh_delay_s": 91}

# Every write but the last two of the file, in the order they are sent: method, path, body, status, and fields of the answer
# (of its `error` when it has one). The refusals are those of the handler, which has read the body by then.
WRITES = [
    ("POST", "auth/login", {"pin": WRONG_PIN}, 401, {"code": "wrong_pin"}),
    # User commands: no installer maximum yet, mode Normal.
    ("POST", "commands/permanent-limit", {"limit_ma": 7000}, 422, {"code": "limit_out_of_range"}),
    ("POST", "commands/temporary-limit", {"limit_ma": 7000, "duration_s": 600}, 422, {"code": "limit_out_of_range"}),
    ("POST", "commands/clear-temporary-limit", {}, 200, {"settings_rev": ANY}),
    ("POST", "commands/clear-session-limit", {}, 200, {"settings_rev": ANY}),
    ("POST", "commands/session-limit", {"energy_wh": 9000}, 200, {"settings_rev": ANY}),
    ("POST", "commands/boost", {"duration_s": 900}, 409, {"code": "boost_not_needed"}),
    ("POST", "commands/stop-boost", {}, 200, {"settings_rev": ANY}),
    ("POST", "commands/pause", {}, 200, {"settings_rev": ANY}),
    ("POST", "commands/resume", {}, 409, {"code": "gate_closed"}),
    ("POST", "commands/mode", {"mode": "off"}, 200, {"settings_rev": ANY}),
    ("PUT", "schedule", SCHEDULE, 200, SCHEDULE),
    # Installer resources: each answers with the value it took.
    ("PUT", "installer/limits", {"max_current_ma": 16_000, "phases": 3}, 200, {"max_current_ma": 16_000, "phases": 3}),
    ("PUT", "installer/system", SYSTEM, 200, {"restart_required": True}),
    ("PUT", "installer/voltage", VOLTAGE, 200, {"restart_required": True}),
    ("PUT", "installer/host-names", HOST_NAMES, 200, {"restart_required": True}),
    # A page that is always protected cannot be named; the password of the request is not looked at.
    ("PUT", "installer/access", {"open_pages": ["electrical"], "current_pin": TEST_PIN}, 422,
     {"code": "invalid_field", "field": "open_pages"}),
    ("POST", "installer/input-token", {"action": "issue", "current_pin": TEST_PIN}, 200, {"token": ANY}),
    ("PUT", "installer/mqtt", MQTT, 200, {"port": 1884, "base_topic": "nova/x"}),
    ("PUT", CERTIFICATE, b"not a certificate", 422, {"code": "invalid_field", "field": "certificate"}),
    ("DELETE", CERTIFICATE, {}, 200, {"certificate_set": False}),
    ("PUT", "installer/measurements", MEASUREMENTS, 200, MEASUREMENTS),
    ("PUT", "installer/vehicle", VEHICLE, 200, VEHICLE),
    ("PUT", "installer/wake", WAKE, 200, WAKE),
    ("PUT", "installer/shedding", SHEDDING, 200, SHEDDING),
    ("PUT", "installer/solar", SOLAR, 200, SOLAR),
    ("PUT", "installer/led", LED, 200, LED),
    ("PUT", "installer/display-text", DISPLAY_TEXT, 200, DISPLAY_TEXT),
    # Too short: its 200 is the answer of `installer/system`.
    ("PUT", "installer/ap-password", {"ap_psk": "short"}, 422, {"code": "invalid_field", "field": "ap_psk"}),
    ("POST", "installer/energy/import", {"controller_total_wh": 400_000}, 503, {"code": "link_not_ready"}),
    ("POST", "installer/energy/reset", {"confirm": "energy-reset"}, 200, {"total_wh": 0}),
    ("PUT", "installer/rfid", {"required": False, "remote_start": False}, 200, {"required": False, "badges": []}),
    ("POST", "installer/rfid/remove", {"name": "nobody"}, 404, {"code": "not_found"}),
    ("POST", "installer/rfid/scan", {"name": ""}, 400, {"code": "invalid_body"}),
    ("POST", "installer/rfid/cancel", {}, 200, {"badges": []}),
    ("PUT", "installer/console", {"rapi_console": True}, 200, {"rapi_console": True}),
    ("POST", "installer/console/rapi", {"command": "$GV"}, 409, {"code": "link_not_ready"}),
    ("POST", "installer/wifi-scan", {}, 200, {"networks": ANY}),
    # No password for a network that is not the stored one: refused by the `wifi` task.
    ("POST", "installer/wifi-join", {"wifi_ssid": "other-network"}, 422, {"code": "invalid_field", "field": "wifi_psk"}),
    # This unit has no controller: nothing can be written to it.
    ("PUT", "installer/controller", {"service_level": 1}, 409, {"code": "controller_state_unknown"}),
    ("PUT", "installer/controller/calibration", {"current_calibration": {"scale": 220, "offset_ma": 0}}, 409,
     {"code": "controller_state_unknown"}),
    ("PUT", "installer/controller/display", {"display_type": "colour"}, 409, {"code": "controller_state_unknown"}),
    ("POST", "installer/controller/restart", {}, 409, {"code": "link_not_ready"}),
    ("POST", "installer/factory-reset", {"confirm": "factory-reset", "current_pin": WRONG_PIN}, 401, {"code": "wrong_pin"}),
    ("POST", "auth/pin", {"new_pin": "135790", "current_pin": WRONG_PIN}, 401, {"code": "wrong_pin"}),
    # This unit has no clock to check a certificate with.
    ("POST", DOWNLOAD, {"version": "v1.2.0"}, 409, {"code": "clock_not_set"}),
    ("POST", FIRMWARE, None, 401, {"code": "pin_required"}),
]
# The reports of the readings (`m3-http-inputs`), which only the input token opens: a good value of each.
REPORTS = {"inputs/measurements": {"grid_power_w": -2300.5}, "inputs/vehicle": {"soc_pct": 62}}
# The last two tests.
LAST = [("POST", "auth/logout", {}), ("POST", "installer/restart", {})]


def _needs_session(path: str) -> bool:
    return path.startswith("installer/") or path in ("auth/logout", "auth/pin")


@pytest.fixture(scope="module")
def unit(image, chip):  # noqa: F811
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "api-routes"
    shutil.rmtree(workdir, ignore_errors=True)
    workdir.mkdir(parents=True)
    nvs = nova_nvs_image(workdir, "claimed", ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""])
    emu = Emu(chip, copy_with_nvs(image, workdir, "claimed", nvs), workdir / "claimed.log", timeout_s=900)
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=90, what="HTTP on the station address")
        yield emu
    finally:
        emu.stop()


def send(unit, method: str, path: str, body=None, token: str | None = None, *, host: str = STATION, **headers):
    """(status, document) of one request; a `body` that is not bytes is sent as JSON. The upload gets 100 bytes. No
    answer may carry a CORS header (design D4)."""
    if method == "POST" and path == FIRMWARE:
        body, headers = b"x" * 100, {"Content-Type": "application/octet-stream", **headers}
    elif method != "GET":
        kind = "application/octet-stream" if (method, path) == ("PUT", CERTIFICATE) else "application/json"
        headers = {"Content-Type": kind, **headers}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    raw = body if isinstance(body, bytes) else b"" if body is None else json.dumps(body).encode()
    # The access point may reset a connection while its two tasks close the one before.
    request = http_request_retry if host == AP_ADDRESS else http_request
    status, answered, doc = request(unit.port, method, API + path, host=host, headers=headers, body=raw, timeout=20)
    cors = [name for name in answered if name.lower().startswith("access-control-")]
    assert not cors, (method, path, status, cors)
    return status, doc


def code(answer) -> tuple[int, str | None]:
    status, doc = answer
    return status, (doc or {}).get("error", {}).get("code")


@pytest.fixture(scope="module")
def token(unit) -> str:
    status, doc = send(unit, "POST", "auth/login", {"pin": TEST_PIN})
    assert status == 200, (status, doc)
    return doc["token"]


def gated_routes() -> list[tuple[str, str, tuple[str, ...]]]:
    """(method, path, pages) of every route behind a session, from the table that the API's host test checks: open
    while one of the pages is, never with no page."""
    source = (REPO / "crates" / "api" / "src" / "route" / "access_tests.rs").read_text()
    rows = re.findall(r'^    \("([A-Z]+)", "/api/v1/([^"]+)", Some\(&\[([^\]]*)\]\)\),', source, re.M)
    return [(method, path, tuple(re.findall(r'"([a-z]+)"', pages))) for method, path, pages in rows]


def login(unit, host: str = STATION) -> str:
    status, doc = send(unit, "POST", "auth/login", {"pin": TEST_PIN}, host=host)
    assert status == 200, (status, doc)
    return doc["token"]


def info(unit, host: str = STATION) -> dict:
    status, doc = send(unit, "GET", "info", host=host)
    assert status == 200, (status, doc)
    return doc


def set_pages(unit, token: str, pages, host: str = STATION) -> None:
    """Leave exactly `pages` open, and check that `info` says so."""
    body = {"open_pages": list(pages), "current_pin": TEST_PIN}
    answer = send(unit, "PUT", "installer/access", body, token, host=host)
    assert answer == (200, {}), (pages, answer)
    assert info(unit, host)["open_pages"] == [p for p in PAGES if p in pages]


def record(unit, what: str, host: str = STATION) -> None:
    """The stack and the heap after the paths of `what`, in the guest's own figures."""
    request = http_request_retry if host == AP_ADDRESS else http_request
    status, _, doc = request(unit.port, "GET", "/debug/stats", host=host, timeout=20)
    assert status == 200, (status, doc)
    stack, heap = doc["stack"], doc["heap"]
    print(f"{what}: main stack {stack['main_used']} of {stack['main_total']} B, "
          f"heap free {heap['free']} B, lowest {heap['min_free']} B")
    assert stack["main_used"] <= STACK_BOUND, stack


def boots(unit) -> int:
    return unit.log.read_text(errors="replace").count("config: System ")


def restart(unit, token: str | None, host: str = STATION) -> None:
    """A restart over the API, then the next boot answering."""
    before = boots(unit)
    assert send(unit, "POST", "installer/restart", {}, token, host=host) == (202, {})
    wait_until(lambda: boots(unit) > before and _info_ok(unit.port, host), timeout_s=120, what="the unit back")


def test_the_tables_name_every_route(chip):  # noqa: F811 (skipped with the others on the classic chip)
    source = (REPO / "crates" / "api" / "tests" / "http_routes.rs").read_text()
    routes = set(re.findall(r'^    \("([A-Z]+)", "/api/v1/([^"]+)",', source, re.M))
    ours = ({("GET", path) for path in READS} | {(m, p) for m, p, *_ in WRITES + LAST} | {("GET", "events")}
            | {("POST", path) for path in REPORTS})
    assert ours == routes
    # The page matrix is read from another file: it names every route behind a session, and the schedule write.
    assert {(m, p) for m, p, _ in gated_routes()} == {
        (m, p) for m, p in routes if _needs_session(p) or (m, p) == ("PUT", "schedule")}


def test_no_session_no_installer_route(unit):
    wrong = []
    for method, path, body in [("GET", p, None) for p in READS] + [w[:3] for w in WRITES] + LAST:
        if not _needs_session(path):
            continue
        for sent, bearer in ((body, None), (b"garbage", None), (body, "0" * 32)):
            answer = send(unit, method, path, sent, bearer)
            # A download reads its body before the session (`api::firmware_update`, order of refusals).
            expected = (400, "invalid_body") if (path, sent) == (DOWNLOAD, b"garbage") else NO_SESSION
            if code(answer) != expected:
                wrong.append((method, path, sent, bearer, answer))
    assert not wrong


def test_every_read_gives_its_own_document(unit, token):
    # `state` is 503 until the control core has published once.
    wait_until(lambda: send(unit, "GET", "state")[0] == 200, timeout_s=30, what="the first state")
    wrong = []
    for path in READS:
        # A user route is open: it gets no token.
        status, doc = send(unit, "GET", path, token=token if _needs_session(path) else None)
        if status != 200 or [p for p, field in READS.items() if field in doc] != [path]:
            wrong.append((path, status, doc))
    assert not wrong


def test_a_malformed_body_is_refused_by_every_write(unit, token):
    """400 with a session, where `test_no_session_no_installer_route` gets 401 for the same body."""
    wrong = []
    for method, path, *_ in WRITES + LAST:
        if path in (FIRMWARE, CERTIFICATE):  # the image; the DER, and a DELETE that ignores its body
            continue
        answer = send(unit, method, path, b"garbage", token if _needs_session(path) else None)
        if code(answer) != (400, "invalid_body"):
            wrong.append((method, path, answer))
    assert not wrong


def test_every_write_reaches_its_handler(unit, token):
    wrong = []
    for method, path, body, status, fields in WRITES:
        got, doc = send(unit, method, path, body, token if _needs_session(path) else None)
        answer = (doc or {}).get("error", doc or {})
        if got != status or any(k not in answer or v not in (ANY, answer[k]) for k, v in fields.items()):
            wrong.append((method, path, got, doc))
    assert not wrong

    # What the answers alone do not tell.
    def state() -> bool:
        doc = send(unit, "GET", "state")[1]
        return doc["mode"] == "off" and (doc["session_limit"] or {}).get("target_wh") == 9000

    wait_until(state, timeout_s=5, what="mode Off and the session limit in the state", step_s=0.2)
    assert send(unit, "GET", "schedule")[1]["goal_wh"] == 9000
    assert send(unit, "GET", "installer/voltage", token=token)[1] == VOLTAGE
    assert send(unit, "GET", "installer/host-names", token=token)[1] == HOST_NAMES
    assert send(unit, "GET", "installer/wake", token=token)[1] == WAKE
    assert send(unit, "GET", "installer/led", token=token)[1] == LED
    assert send(unit, "GET", "installer/display-text", token=token)[1] == DISPLAY_TEXT
    assert unit.log.read_text(errors="replace").count("reset: PIN check started") == 1


def test_a_report_takes_the_input_token_and_no_other(unit, token):
    """With every page open too. The writes before left both inputs without a source: 422 names the value."""
    issue = {"action": "issue", "current_pin": TEST_PIN}
    input_token = send(unit, "POST", "installer/input-token", issue, token)[1]["token"]
    set_pages(unit, token, PAGES)
    wrong = []
    for path, body in REPORTS.items():
        for bearer in (None, token, "0" * 64):
            answer = send(unit, "POST", path, body, bearer)
            if code(answer) != NO_SESSION:
                wrong.append((path, bearer is not None, answer))
        for sent, expected in ((b"garbage", (400, "invalid_body")), (body, (422, "invalid_field"))):
            answer = send(unit, "POST", path, sent, input_token)
            if code(answer) != expected:
                wrong.append((path, sent, answer))
    assert not wrong

    assert send(unit, "PUT", "installer/measurements",
                {**MEASUREMENTS, "grid_power_topic": "", "http_inputs": ["grid_power"]}, token)[0] == 200
    assert send(unit, "PUT", "installer/vehicle", {**VEHICLE, "soc_topic": "", "http_inputs": ["soc"]}, token)[0] == 200
    for path, body in REPORTS.items():
        assert send(unit, "POST", path, body, input_token) == (200, {"accepted": True})
    readings = send(unit, "GET", "installer/measurements", token=token)[1]["readings"]
    assert readings["grid_power"]["value_milli"] == -2_300_500
    assert send(unit, "GET", "installer/vehicle", token=token)[1]["readings"]["soc"]["value_milli"] == 62_000

    # The connection closes after a 200 and after a 401, and the answer says so: a second request sent with the report has
    # no answer. The same two requests on another route have two.
    def answers(path: str, bearer: str, body: dict) -> list[tuple[bytes, bytes]]:
        """The status and the `Connection` header of each answer."""
        raw = json.dumps(body)
        request = (f"POST {API}{path} HTTP/1.1\r\nHost: {STATION}\r\nContent-Type: application/json\r\n"
                   f"Authorization: Bearer {bearer}\r\nContent-Length: {len(raw)}\r\n\r\n{raw}{SMUGGLED}")
        heads = re.findall(rb"HTTP/1\.1 (\d{3}) (.*?)\r\n\r\n", raw_exchange(unit.port, request.encode()), re.DOTALL)
        return [(status, b",".join(re.findall(rb"(?i)\r\nconnection: *([^\r]*)", head))) for status, head in heads]

    for path, body in REPORTS.items():
        assert answers(path, input_token, body) == [(b"200", b"close")], path
        assert answers(path, "0" * 64, body) == [(b"401", b"close")], path
    assert answers("auth/login", input_token, {}) == [(b"400", b"keep-alive"), (b"200", b"keep-alive")]

    # Back to the topics: a selected HTTP input refuses one, and the last test sets one.
    assert send(unit, "PUT", "installer/measurements", {**MEASUREMENTS, "http_inputs": []}, token)[0] == 200
    assert send(unit, "PUT", "installer/vehicle", {**VEHICLE, "http_inputs": []}, token)[0] == 200


def test_an_upgrade_is_taken_on_the_event_stream_only(unit, token):
    """A request that asks for an upgrade is routed like any other, and only `events` is upgraded."""
    upgrade = {"Connection": "Upgrade", "Upgrade": "websocket", "Sec-WebSocket-Version": "13",
               "Sec-WebSocket-Key": "dGhlIHNhbXBsZSBub25jZQ=="}
    assert send(unit, "GET", "events", **upgrade)[0] == 101
    assert code(send(unit, "GET", "events")) == (426, "upgrade_required")
    status, doc = send(unit, "GET", "info", **upgrade)
    assert status == 200 and "api_version" in doc, (status, doc)
    assert code(send(unit, "GET", "installer/limits", **upgrade)) == NO_SESSION
    status, doc = send(unit, "GET", "installer/limits", token=token, **upgrade)
    assert status == 200 and "phases" in doc, (status, doc)


def test_logout_ends_the_session(unit, token):
    assert send(unit, "POST", "auth/logout", {}, token) == (200, {})
    assert code(send(unit, "GET", "installer/limits", token=token)) == NO_SESSION


def test_scenario_each_page_opens_its_routes_and_no_other(unit):
    """Scenarios of "pages open one by one": without a token, with no page open, with the ten, then with each alone,
    every route behind a session answers as its pages say. An open read is 200, an open write gets as far as its body
    (400), an open upload as far as the image (422), an open download as far as the clock (409); all else is 401. Each change of the pages follows the one before
    at once, and is accepted."""
    token = login(unit)
    routes = gated_routes()
    wrong = []
    for opened in [(), PAGES, *((page,) for page in PAGES)]:
        set_pages(unit, token, opened)
        for method, path, pages in routes:
            sent, served = None, 200
            expected_code = None
            if path == FIRMWARE:
                served, expected_code = 422, "invalid_image"
            elif path == DOWNLOAD:
                sent, served, expected_code = {"version": "v1.2.0"}, 409, "clock_not_set"
            elif method != "GET":
                sent, served, expected_code = b"garbage", 400, "invalid_body"
            expected = (served, expected_code) if set(pages) & set(opened) else NO_SESSION
            answer = send(unit, method, path, sent)
            if code(answer) != expected:
                wrong.append((opened, method, path, answer))
    assert not wrong
    record(unit, "every route with every choice of pages")


def test_scenario_no_route_answers_a_preflight(unit):
    """Design D4: an OPTIONS request as a browser sends one before a cross-site write is 405, without a CORS header
    (`send` checks the header on this and on every other answer), with the ten pages open."""
    set_pages(unit, login(unit), PAGES)
    wrong = []
    preflight = {"Origin": f"http://{STATION}", "Access-Control-Request-Method": "PUT",
                 "Access-Control-Request-Headers": "content-type"}
    for path in sorted({p for p in READS} | {p for _, p, *_ in WRITES + LAST} | set(REPORTS) | {"events"}):
        answer = send(unit, "OPTIONS", path, **preflight)
        if code(answer) != (405, "method_not_allowed"):
            wrong.append((path, answer))
    assert not wrong


def test_scenario_factory_reset_still_asks_with_every_page_open(unit):
    """"The factory reset is never open": the whole confirmed request without a token, or with one that is no session,
    is 401; no password is checked and the unit stays claimed."""
    set_pages(unit, login(unit), PAGES)
    checks = unit.log.read_text(errors="replace").count("reset: PIN check started")
    body = {"confirm": "factory-reset", "current_pin": TEST_PIN}
    for bearer in (None, "0" * 32):
        assert code(send(unit, "POST", "installer/factory-reset", body, bearer)) == NO_SESSION
    assert unit.log.read_text(errors="replace").count("reset: PIN check started") == checks
    assert send(unit, "GET", "state")[1]["installer"]["pin_status"] == "claimed"


def test_scenario_protected_schedule(unit):
    """"Protected Schedule": the write is 401 without a token and stored with one; the read stays open."""
    token = login(unit)
    set_pages(unit, token, ())
    stored = send(unit, "GET", "schedule")[1]["goal_wh"]
    changed = {**SCHEDULE, "goal_wh": 8000}
    assert stored != 8000
    assert code(send(unit, "PUT", "schedule", changed)) == NO_SESSION
    assert send(unit, "GET", "schedule")[1]["goal_wh"] == stored
    assert send(unit, "PUT", "schedule", changed, token)[0] == 200
    assert send(unit, "GET", "schedule")[1]["goal_wh"] == 8000


def test_scenario_wrong_password_on_access_does_not_hold_the_login(unit):
    """Review 3.4: a wrong password on `installer/access` is counted, and the login right after it is not held at
    429; the choice does not change."""
    token = login(unit)
    before = info(unit)["open_pages"]
    wrong = {"open_pages": list(PAGES), "current_pin": WRONG_PIN}
    assert code(send(unit, "PUT", "installer/access", wrong, token)) == (401, "wrong_pin")
    assert send(unit, "POST", "auth/login", {"pin": TEST_PIN})[0] == 200
    assert info(unit)["open_pages"] == before


def test_scenario_open_mqtt_page_keeps_the_password_at_its_broker(unit):
    """"A stored password never follows a new address" (design D11): on an open MQTT page, another host or port
    without the password is 422 `password`, with or without a session, and nothing changes; with the password, or
    with `""` which clears it, the address changes."""
    token = login(unit)
    set_pages(unit, token, ("mqtt",))
    stored = {**MQTT, "host": "broker.lan", "port": 1883, "user": "nova", "password": "l2-broker-Pw4"}
    assert send(unit, "PUT", "installer/mqtt", stored)[0] == 200
    same = {k: v for k, v in stored.items() if k != "password"}
    wrong = []
    for change in ({"host": "other.lan"}, {"port": 1884}, {"host": "other.lan", "port": 8883}):
        for bearer in (None, token):
            status, doc = send(unit, "PUT", "installer/mqtt", {**same, **change}, bearer)
            if status != 422 or (doc["error"]["code"], doc["error"]["field"]) != ("invalid_field", "password"):
                wrong.append((change, bearer, status, doc))
    assert not wrong
    status, doc = send(unit, "GET", "installer/mqtt")
    assert (doc["host"], doc["port"], doc["password_set"]) == ("broker.lan", 1883, True), doc
    assert send(unit, "PUT", "installer/mqtt", same)[0] == 200
    assert send(unit, "PUT", "installer/mqtt", {**stored, "host": "other.lan"})[0] == 200
    assert send(unit, "PUT", "installer/mqtt", {**stored, "host": "third.lan", "password": ""})[0] == 200
    status, doc = send(unit, "GET", "installer/mqtt")
    assert (doc["host"], doc["password_set"]) == ("third.lan", False), doc


def test_scenario_the_three_system_routes_lose_nothing(unit):
    """"One record, three routes" (design D9): `installer/system` (open Network page), `installer/voltage` and
    `installer/host-names` one after the other, in two orders, keep what the others stored; two at once are one 200
    and one 503 `busy`. The open page changes neither the voltage nor the names."""
    token = login(unit)
    set_pages(unit, token, ("network",))

    def stored() -> tuple:
        system = send(unit, "GET", "installer/system")[1]
        return (system["hostname"], system["sntp_server"],
                send(unit, "GET", "installer/voltage", token=token)[1]["nominal_voltage_mv"],
                send(unit, "GET", "installer/host-names", token=token)[1]["extra_host_names"])

    def system(sntp: str):
        return send(unit, "PUT", "installer/system", {**SYSTEM, "sntp_server": sntp})

    def voltage(mv: int):
        return send(unit, "PUT", "installer/voltage", {"nominal_voltage_mv": mv}, token)

    def names(*hosts: str):
        return send(unit, "PUT", "installer/host-names", {"extra_host_names": list(hosts)}, token)

    assert system("ntp.lan")[0] == 200
    assert voltage(232_000)[0] == 200
    assert names("nova.lan", "charger.lan")[0] == 200
    assert stored() == (HOSTNAME, "ntp.lan", 232_000, ["nova.lan", "charger.lan"])
    assert names("nova.lan")[0] == 200
    assert voltage(231_000)[0] == 200
    assert system("")[0] == 200
    assert stored() == (HOSTNAME, "", 231_000, ["nova.lan"])

    for extra in (HOST_NAMES, VOLTAGE):
        assert code(send(unit, "PUT", "installer/system", {**SYSTEM, **extra})) == (400, "invalid_body"), extra

    def delay(ms: int) -> None:
        status, _, doc = http_request(unit.port, "POST", "/debug/config-delay",
                                      headers={"Content-Type": "application/json"}, body=b'{"ms":%d}' % ms)
        assert status == 200, (status, doc)

    first: list = []
    delay(2000)
    try:
        time.sleep(0.6)  # the delay applies from the config task's next observation
        running = threading.Thread(target=lambda: first.append(voltage(233_000)))
        running.start()
        time.sleep(0.3)  # the first PUT has staged and holds the lock until its verdict
        second = names("other.lan")
        assert running.is_alive(), "the first PUT ended before the second was answered: no contention tested"
        running.join(timeout=30)
    finally:
        delay(0)
    assert code(second) == (503, "busy"), second
    assert first and first[0][0] == 200, first
    assert stored() == (HOSTNAME, "", 233_000, ["nova.lan"])
    record(unit, "the MQTT and system writes")


def next_info(client: WsClient, check, timeout_s: float) -> tuple[dict, float]:
    """The first `info` of the stream that satisfies `check`, and how long it took to come."""
    started = time.monotonic()
    while True:
        message = client.recv_json(timeout=max(0.1, started + timeout_s - time.monotonic()))
        if message["type"] == "info" and check(message["info"]):
            return message["info"], time.monotonic() - started
        assert time.monotonic() - started < timeout_s, ("no such info message", message)


def test_scenario_pages_and_phases_reach_a_stream_client(unit):
    """Review 3.4: a change of the open pages, then of the phases, reaches a connected client within 5 s (8 s on the
    host's clock: the firmware sends `info` at most every 5 s of its own)."""
    token = login(unit)
    set_pages(unit, token, ("schedule",))
    client = WsClient.connect(unit.port, host=STATION)
    try:
        next_info(client, lambda d: (d["open_pages"], d["phases"]) == (["schedule"], 3), 10)
        set_pages(unit, token, ("schedule", "vehicle"))
        _, pages_s = next_info(client, lambda d: d["open_pages"] == ["schedule", "vehicle"], 8)
        limits = {"max_current_ma": 16_000, "phases": 1}
        assert send(unit, "PUT", "installer/limits", limits, token)[0] == 200
        _, phases_s = next_info(client, lambda d: d["phases"] == 1, 8)
        print(f"info after a change: pages {pages_s:.1f} s, phases {phases_s:.1f} s")
    finally:
        client.close()


def test_scenario_open_page_used_then_closed_across_a_restart(unit):
    """"One page opened": used without a token, the unit restarted from the open Network page without one, `info` and
    the stream right after the boot, the page still open, then closed and 401."""
    set_pages(unit, login(unit), ("vehicle", "network"))
    assert send(unit, "PUT", "installer/vehicle", {**VEHICLE, "soc_topic": "car/soc2"})[0] == 200
    both = {**WAKE, "short_charge": True}
    assert send(unit, "PUT", "installer/wake", both) == (200, both)
    restart(unit, None)
    after = info(unit)
    assert (after["open_pages"], after["phases"]) == (["vehicle", "network"], 1), after
    client = WsClient.connect(unit.port, host=STATION)
    try:
        doc, _ = next_info(client, lambda d: True, 10)
        assert (doc["open_pages"], doc["phases"]) == (["vehicle", "network"], 1), doc
    finally:
        client.close()
    assert send(unit, "GET", "installer/wake") == (200, both)
    status, doc = send(unit, "GET", "installer/vehicle")
    assert status == 200 and doc["soc_topic"] == "car/soc2", (status, doc)
    assert send(unit, "PUT", "installer/vehicle", VEHICLE)[0] == 200
    # The name stored before the restart is an allowed Host now.
    assert send(unit, "GET", "info", host="nova.lan")[0] == 200
    set_pages(unit, login(unit), ())
    assert code(send(unit, "GET", "installer/wake")) == NO_SESSION
    assert code(send(unit, "PUT", "installer/wake", WAKE)) == NO_SESSION
    assert code(send(unit, "GET", "installer/vehicle")) == NO_SESSION
    assert code(send(unit, "PUT", "installer/vehicle", VEHICLE)) == NO_SESSION


def test_restart_is_accepted_then_done(unit):
    restart(unit, login(unit))
    record(unit, "after a restart")


@pytest.fixture(scope="module")
def ap_unit(unit, image, chip):  # noqa: F811
    """An unclaimed unit whose system record does not read, so with no network: its access point runs. The station
    unit is stopped first."""
    unit.stop()
    workdir = unit.log.parent
    nvs = nova_nvs_image(workdir, "lost", ["--fixture", "l2", "--hostname", HOSTNAME], pin=False)
    flash = copy_with_nvs(image, workdir, "lost", damage_last_item(nvs.read_bytes()))
    emu = Emu(chip, flash, workdir / "lost.log", ap_password=DEFAULT_AP_PSK, timeout_s=600)
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        yield emu
    finally:
        emu.stop()


def test_scenario_open_page_through_the_access_point_and_a_lost_system_record(ap_unit):
    """The open page through the charger's own Wi-Fi: used without a token, a foreign Host or Origin refused, the
    rest protected. The unit's system record is unreadable: the warning stays after a host name write from the open
    Network page and after a restart, until the voltage itself is stored (design D9)."""
    unit = ap_unit
    assert "config: System Unreadable" in unit.log.read_text(errors="replace")

    def warned() -> bool:
        return "system_config_unreadable" in send(unit, "GET", "state", host=AP_ADDRESS)[1]["warnings"]

    wait_until(lambda: send(unit, "GET", "state", host=AP_ADDRESS)[0] == 200, timeout_s=30, what="the first state")
    assert warned()
    assert send(unit, "POST", "auth/pin", {"new_pin": TEST_PIN}, host=AP_ADDRESS)[0] == 200
    set_pages(unit, login(unit, AP_ADDRESS), ("vehicle", "network"), host=AP_ADDRESS)

    assert send(unit, "PUT", "installer/vehicle", VEHICLE, host=AP_ADDRESS)[0] == 200
    changed = {**VEHICLE, "soc_topic": "evil/soc"}
    refused = []
    for host, headers in (("evil.example", {}), (STATION, {}), (AP_ADDRESS, {"Origin": "http://evil.example"}),
                          (AP_ADDRESS, {"Origin": "null"})):
        for method, body in (("GET", None), ("PUT", changed)):
            answer = send(unit, method, "installer/vehicle", body, host=host, **headers)
            if code(answer) != (403, "origin_rejected"):
                refused.append((host, headers, method, answer))
    assert not refused
    status, doc = send(unit, "GET", "installer/vehicle", host=AP_ADDRESS)
    assert status == 200 and doc["soc_topic"] == "car/soc", (status, doc)
    assert code(send(unit, "GET", "installer/limits", host=AP_ADDRESS)) == NO_SESSION

    assert send(unit, "PUT", "installer/system", SYSTEM, host=AP_ADDRESS)[0] == 200
    assert warned()
    restart(unit, None, AP_ADDRESS)
    wait_until(lambda: send(unit, "GET", "state", host=AP_ADDRESS)[0] == 200, timeout_s=30, what="the first state")
    assert warned(), "the host name write and the restart must keep the warning"
    assert send(unit, "GET", "installer/system", host=AP_ADDRESS)[1]["hostname"] == HOSTNAME
    token = login(unit, AP_ADDRESS)
    status, doc = send(unit, "GET", "installer/voltage", token=token, host=AP_ADDRESS)
    assert doc == {"nominal_voltage_mv": 230_000}, (status, doc)
    assert send(unit, "PUT", "installer/voltage", doc, token, host=AP_ADDRESS)[0] == 200
    wait_until(lambda: not warned(), timeout_s=10, what="the warning gone", step_s=0.2)
    record(unit, "the access point unit", AP_ADDRESS)
