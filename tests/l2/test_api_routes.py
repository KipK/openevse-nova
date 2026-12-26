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
- `test_an_upgrade_is_taken_on_the_event_stream_only`, then a logout and a restart, which end the session and the unit.

The tests share one unit and run in file order, about 15 s in all. Logs in `artifacts/api-routes/`. Switched on by
NOVA_L2_HTTP=1, esp32s3 only (as `test_http.py`). The emulated chain only, never hardware.
"""
import json
import os
import re
import shutil
from pathlib import Path

import pytest

from nvs_support import REPO, TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import HOSTNAME, STATION, Emu, _info_ok, chip, http_request, image, wait_until  # noqa: F401 (fixtures)

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

API = "/api/v1/"
WRONG_PIN = "000000"
FIRMWARE = "installer/firmware"
NO_SESSION = (401, "unauthorized")

# Every GET: a field that only its document has.
READS = {
    "state": "closed_gates",
    "info": "api_version",
    "schedule": "slots",
    "installer/limits": "phases",
    "installer/energy": "import_allowed",
    "installer/system": "nominal_voltage_mv",
    "installer/mqtt": "base_topic",
    "installer/measurements": "grid_power_topic",
    "installer/vehicle": "soc_topic",
    "installer/shedding": "fallback",
    "installer/solar": "hold_s",
}

ANY = object()  # a field that must be there, whatever its value

SCHEDULE = {"enabled": False, "slots": [], "sun_outside": False, "goal_wh": 9000, "time_zone": None}
SYSTEM = {"nominal_voltage_mv": 231_000, "hostname": HOSTNAME, "sntp_server": ""}
MQTT = {"enabled": False, "host": "", "port": 1884, "protocol": "5", "client_id": "", "user": "", "base_topic": "nova/x"}
MEASUREMENTS = {"grid_power_topic": "meter/power", "grid_current_l1_topic": "", "grid_current_l2_topic": "",
                "grid_current_l3_topic": "", "grid_voltage_topic": ""}
VEHICLE = {"soc_topic": "car/soc", "range_topic": "", "range_unit": "km", "charge_time_left_topic": "",
           "charge_limit_topic": ""}
SHEDDING = {"enabled": False, "power_limit_w": None, "current_limit_ma": None, "refresh_delay_s": 91, "fallback": "stop",
            "rise_filter_s": 61}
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
    ("PUT", "installer/mqtt", MQTT, 200, {"port": 1884, "base_topic": "nova/x"}),
    ("PUT", "installer/measurements", MEASUREMENTS, 200, MEASUREMENTS),
    ("PUT", "installer/vehicle", VEHICLE, 200, VEHICLE),
    ("PUT", "installer/shedding", SHEDDING, 200, SHEDDING),
    ("PUT", "installer/solar", SOLAR, 200, SOLAR),
    # Too short: its 200 is the answer of `installer/system`.
    ("PUT", "installer/ap-password", {"ap_psk": "short"}, 422, {"code": "invalid_field", "field": "ap_psk"}),
    ("POST", "installer/energy/import", {"controller_total_wh": 400_000}, 503, {"code": "link_not_ready"}),
    ("POST", "installer/energy/reset", {"confirm": "energy-reset"}, 200, {"total_wh": 0}),
    ("PUT", "installer/console", {"rapi_console": True}, 200, {"rapi_console": True}),
    ("POST", "installer/console/rapi", {"command": "$GV"}, 409, {"code": "link_not_ready"}),
    ("POST", "installer/wifi-scan", {}, 200, {"networks": ANY}),
    # No password for a network that is not the stored one: refused by the `wifi` task.
    ("POST", "installer/wifi-join", {"wifi_ssid": "other-network"}, 422, {"code": "invalid_field", "field": "wifi_psk"}),
    ("POST", "installer/factory-reset", {"confirm": "factory-reset", "current_pin": WRONG_PIN}, 401, {"code": "wrong_pin"}),
    ("POST", "auth/pin", {"new_pin": "135790", "current_pin": WRONG_PIN}, 401, {"code": "wrong_pin"}),
    ("POST", FIRMWARE, None, 401, {"code": "pin_required"}),
]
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
    emu = Emu(chip, copy_with_nvs(image, workdir, "claimed", nvs), workdir / "claimed.log")
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=90, what="HTTP on the station address")
        yield emu
    finally:
        emu.stop()


def send(unit, method: str, path: str, body=None, token: str | None = None, **headers):
    """(status, document) of one request; a `body` that is not bytes is sent as JSON. The upload gets 100 bytes."""
    if path == FIRMWARE:
        body, headers = b"x" * 100, {"Content-Type": "application/octet-stream", **headers}
    elif method != "GET":
        headers = {"Content-Type": "application/json", **headers}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    raw = body if isinstance(body, bytes) else b"" if body is None else json.dumps(body).encode()
    status, _, doc = http_request(unit.port, method, API + path, headers=headers, body=raw, timeout=20)
    return status, doc


def code(answer) -> tuple[int, str | None]:
    status, doc = answer
    return status, (doc or {}).get("error", {}).get("code")


@pytest.fixture(scope="module")
def token(unit) -> str:
    status, doc = send(unit, "POST", "auth/login", {"pin": TEST_PIN})
    assert status == 200, (status, doc)
    return doc["token"]


def test_the_tables_name_every_route(chip):  # noqa: F811 (skipped with the others on the classic chip)
    source = (REPO / "crates" / "api" / "tests" / "http_routes.rs").read_text()
    routes = set(re.findall(r'^    \("([A-Z]+)", "/api/v1/([^"]+)",', source, re.M))
    ours = {("GET", path) for path in READS} | {(m, p) for m, p, *_ in WRITES + LAST} | {("GET", "events")}
    assert ours == routes


def test_no_session_no_installer_route(unit):
    wrong = []
    for method, path, body in [("GET", p, None) for p in READS] + [w[:3] for w in WRITES] + LAST:
        if not _needs_session(path):
            continue
        for sent, bearer in ((body, None), (b"garbage", None), (body, "0" * 32)):
            answer = send(unit, method, path, sent, bearer)
            if code(answer) != NO_SESSION:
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
        if path == FIRMWARE:  # its body is the image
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
    assert send(unit, "GET", "installer/system", token=token)[1]["nominal_voltage_mv"] == 231_000
    assert unit.log.read_text(errors="replace").count("reset: PIN check started") == 1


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


def test_restart_is_accepted_then_done(unit):
    _, doc = send(unit, "POST", "auth/login", {"pin": TEST_PIN})
    assert send(unit, "POST", "installer/restart", {}, doc["token"]) == (202, {})
    wait_until(lambda: "restart: answer written or abandoned, restart requested" in unit.log.read_text(errors="replace"),
               timeout_s=10, what="the restart", step_s=0.2)
