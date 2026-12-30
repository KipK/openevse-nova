"""L2: the token of the readings over HTTP (change `m3-http-inputs`, task 4.1; spec `api-auth` "One persistent input
token" and "Token disclosure", `config` for its record, design I4), on esp-emu with the `test` image alone: no
controller and no vehicle, for a report only has to be accepted or refused, and read back.

One unit, in file order, then a second one booted on the flash that the factory reset of the first one left. A power
cut is the chip held in reset: esp-emu keeps the flash. The shape of the bodies and the lockout are L1; the order of the
checks of a report is in `test_api_routes.py`.

L2 evidence only. Switched on by NOVA_L2_HTTP=1, esp32s3 only. Logs in `artifacts/input-token/`.
"""
import json
import os
import re
import shutil
import socket
import time
from pathlib import Path

import pytest

from console_support import JSON, api, emu_log, login
from http_input_support import OK, TOKEN, code, issue, report, revoke, sources, token_status
from mqtt_support import readings_of
from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image, nvs_row
from test_http import AP_ADDRESS, DEFAULT_AP_PSK, HOSTNAME, STATION, Emu, _info_ok, http_request, wait_until
from test_ota import BANNER
from test_reset import CONFIRMED, FRESH, RESET
from test_smoke_chain import _control

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

ISSUED = "auth: input token issued"
STORED = "config: InputTokenStored"
DENIED = (401, "unauthorized")
NEW_PIN = "135790"


@pytest.fixture(scope="module")
def workdir() -> Path:
    path = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "input-token"
    shutil.rmtree(path, ignore_errors=True)
    path.mkdir(parents=True)
    return path


@pytest.fixture(scope="module")
def image() -> Path:
    path = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if "esp32s3" not in path.name:
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    return path


def _unit(emu: Emu) -> dict:
    return {"port": emu.port, "emu_log": emu.log, "emu_ctl": emu.control_port, "emu": emu}


@pytest.fixture(scope="module")
def unit(image, workdir):
    nvs = nova_nvs_image(workdir, "claimed", ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""])
    emu = Emu("esp32s3", copy_with_nvs(image, workdir, "claimed", nvs), workdir / "claimed.log", timeout_s=1200,
              control=True)
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=120, what="HTTP on the station address")
        unit = _unit(emu)
        login(unit)
        yield unit
    finally:
        emu.stop()


def _power_cycle(unit) -> None:
    banners = emu_log(unit).count(BANNER)
    assert _control(unit["emu_ctl"], "en low") == "ok"
    assert _control(unit["emu_ctl"], "en high") == "ok"
    wait_until(lambda: emu_log(unit).count(BANNER) > banners and _info_ok(unit["port"], STATION), timeout_s=120,
               what="the unit after the power cut", step_s=0.5)
    login(unit)


def _accepts(unit, token: str) -> None:
    """A report with `token` is accepted and its value is read back."""
    unit["watts"] = unit.get("watts", 1000) + 1
    assert report(unit, {"grid_power_w": unit["watts"]}, token=token) == OK
    assert readings_of(unit)["grid_power"]["value_milli"] == unit["watts"] * 1000


def _refuses(unit, *tokens: str) -> None:
    """401 with each of `tokens`, and the reading untouched."""
    before = readings_of(unit)["grid_power"]
    for token in tokens:
        assert code(report(unit, {"grid_power_w": 499_999}, token=token)) == DENIED
    after = readings_of(unit)["grid_power"]
    assert (before and before["value_milli"]) == (after and after["value_milli"]), (before, after)


def test_scenario_issued_once_and_kept_by_a_power_cut(unit):
    """"One persistent input token": none at first, then 64 hex digits once; the status never gives it back. It works
    at once, after a PIN change, after a logout and after a power cut."""
    assert token_status(unit) is False
    assert code(report(unit, {"grid_power_w": 1}, token="0" * 64)) == DENIED
    token = issue(unit)
    assert token_status(unit) is True
    sources(unit, ("grid_power",))
    _accepts(unit, token)
    for new, current in ((NEW_PIN, TEST_PIN), (TEST_PIN, NEW_PIN)):
        assert api(unit, "POST", "/api/v1/auth/pin", {"new_pin": new, "current_pin": current}, session=True)[0] == 200
        login(unit, new)
        assert report(unit, {"grid_power_w": 5}, token=token) == OK
    assert api(unit, "POST", "/api/v1/auth/logout", {}, session=True)[0] == 200
    assert report(unit, {"grid_power_w": 5}, token=token) == OK
    _power_cycle(unit)
    assert token_status(unit) is True and readings_of(unit)["grid_power"] is None
    _accepts(unit, token)


def test_scenario_replaced_token_never_works_again(unit):
    """"No stale authorization", across a power cut: B replaces A, at once and after it. A wrong PIN replaces nothing."""
    first = unit["token"]
    wrong = api(unit, "POST", TOKEN, {"action": "issue", "current_pin": "000000"}, session=True, timeout=30)
    assert code(wrong) == (401, "wrong_pin")
    _accepts(unit, first)
    second = issue(unit)
    assert second != first
    for cut in (False, True):
        if cut:
            _power_cycle(unit)
        _refuses(unit, first)
        _accepts(unit, second)
    unit["retired"] = [first]


def _send_issue(unit, part: float = 1.0) -> socket.socket:
    """The first `part` of an issue request, its connection still open."""
    body = json.dumps({"action": "issue", "current_pin": TEST_PIN}).encode()
    head = (f"POST {TOKEN} HTTP/1.1\r\nHost: {STATION}\r\nContent-Type: application/json\r\n"
            f"Authorization: {unit['auth']['Authorization']}\r\nContent-Length: {len(body)}\r\n\r\n")
    sock = socket.create_connection(("127.0.0.1", unit["port"]), timeout=10)
    sock.sendall(head.encode() + body[:round(len(body) * part)])
    return sock


def test_scenario_client_lost_during_issue(unit):
    """"Lost issue response". Lost before the end of its request, the client changes nothing. Lost while the token
    waits for its store, it stops nothing: the new token is in force and nobody has it, the old one is refused, also after
    a power cut, the status says configured, and the installer replaces it."""
    kept = unit["token"]
    count = emu_log(unit).count(ISSUED)
    _send_issue(unit, part=0.5).close()
    time.sleep(6)  # past the 5 s that a request has
    assert emu_log(unit).count(ISSUED) == count
    _accepts(unit, kept)

    stored = emu_log(unit).count(STORED)
    # The config task is held, so the job of the token waits for its store when the client goes.
    delay = http_request(unit["port"], "POST", "/debug/config-delay", headers=JSON, body=b'{"ms": 3000}')
    assert delay[0] == 200
    time.sleep(1)  # it is held from the next snapshot on, at most 500 ms later
    sock = _send_issue(unit)
    time.sleep(1)
    assert emu_log(unit).count(STORED) == stored, "stored before the client was lost"
    sock.close()
    wait_until(lambda: emu_log(unit).count(STORED) > stored, timeout_s=30, what="the lost token stored", step_s=0.3)
    assert http_request(unit["port"], "POST", "/debug/config-delay", headers=JSON, body=b'{"ms": 0}')[0] == 200
    for cut in (False, True):
        if cut:
            _power_cycle(unit)
        assert token_status(unit) is True
        _refuses(unit, kept)
    unit["retired"].append(kept)
    _accepts(unit, issue(unit))


def test_scenario_revoked_token_stays_refused(unit):
    """Revoked: refused at once and after a power cut, no token configured; the reading stays."""
    token = unit["token"]
    _accepts(unit, token)
    revoke(unit)
    assert readings_of(unit)["grid_power"]["value_milli"] == unit["watts"] * 1000
    unit["retired"].append(token)
    for cut in (False, True):
        if cut:
            _power_cycle(unit)
        assert token_status(unit) is False
        _refuses(unit, *unit["retired"])


@pytest.fixture(scope="module")
def reset_unit(unit, image, workdir):
    """The flash of `unit` after its factory reset, with a token in force before it, on a unit reached over its own
    access point: no stored network is left."""
    last = issue(unit)
    _accepts(unit, last)
    status, _, doc = http_request(unit["port"], "POST", RESET, headers={**JSON, **unit["auth"]}, body=CONFIRMED,
                                  timeout=30)
    assert status == 202, (status, doc)
    wait_until(lambda: FRESH in emu_log(unit), timeout_s=120, what="the unit restarted empty")
    offset, size = nvs_row()
    nvs = unit["emu"].read_region(offset, size, workdir / "reset.nvs")
    unit["emu"].stop()
    assert len(nvs) == size
    emu = Emu("esp32s3", copy_with_nvs(image, workdir, "reset", nvs), workdir / "reset.log", timeout_s=600,
              ap_password=DEFAULT_AP_PSK, control=True)
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        yield {**_unit(emu), "retired": [*unit["retired"], last]}
    finally:
        emu.stop()


def test_scenario_new_claim_after_a_factory_reset_has_no_token(reset_unit):
    """After a factory reset: no report is accepted by the unclaimed unit, and the next owner finds no token; the ones
    of before stay refused, and a new one works."""
    unit = reset_unit

    def ask(method: str, path: str, body=None, bearer: str | None = None) -> tuple[int, dict | None]:
        headers = {**JSON, **({"Authorization": f"Bearer {bearer}"} if bearer else {})}
        status, _, doc = http_request(unit["port"], method, path, host=AP_ADDRESS, headers=headers, timeout=30,
                                      body=b"" if body is None else json.dumps(body).encode())
        return status, doc

    def refused() -> None:
        for token in unit["retired"]:
            assert code(ask("POST", "/api/v1/inputs/measurements", {"grid_power_w": 1}, token)) == DENIED

    refused()
    assert ask("POST", "/api/v1/auth/pin", {"new_pin": NEW_PIN})[0] == 200
    status, doc = ask("POST", "/api/v1/auth/login", {"pin": NEW_PIN})
    assert status == 200, status
    session = doc["token"]
    assert ask("GET", TOKEN, bearer=session) == (200, {"configured": False})
    refused()

    def issued():
        status, doc = ask("POST", TOKEN, {"action": "issue", "current_pin": NEW_PIN}, session)
        assert status in (200, 409), (status, doc)
        return doc.get("token")

    token = wait_until(issued, timeout_s=120, what="a new token", step_s=2)
    # Known: 422 names the input, for no source is set yet.
    assert code(ask("POST", "/api/v1/inputs/measurements", {"grid_power_w": 1}, token)) == (422, "invalid_field")
    refused()


def test_no_token_on_the_console(unit, reset_unit):
    """"Token disclosure": the only long hexadecimal strings of both consoles are none of the tokens."""
    for log in (emu_log(unit), emu_log(reset_unit)):
        for token in reset_unit["retired"]:
            assert token not in log and token[:16] not in log
        assert not re.findall(r"\b[0-9a-f]{64}\b", log)
