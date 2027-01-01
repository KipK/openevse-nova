"""L2: the auth and PIN path of firmware/esp32 (change m1-firmware-integration, task 5.6, design D5; m1-api-v1 spec
`api-auth` "First PIN on an unclaimed unit", "Login issues a short-lived bearer session", "PIN guessing is
throttled"), on the `test` image (esp32s3) booted in esp-emu alone, and the installer-session gate of the hook routes
(design D13, carried over from task 5.2) on the same image built with `force-hook-gate`.

What each test shows (L2: the emulated chip and network, a Python client; never hardware):
- a fresh unit is claimed with a first PIN, then refuses a second claim without a session; a login opens a session
  whose token is 32 hex characters, a PIN change revokes it, a logout ends a session;
- 5 wrong PINs lock the login: the 6th attempt gets 429 with `Retry-After` and `retry_after_s`, the right PIN too;
- neither the test PINs nor a token appear in the console log;
- on a gated image every `/debug/*` route answers 409 `pin_not_set` before the claim, 401 without a session or with
  a wrong or ended token, and is served with a live session; with the ten settings pages open they stay behind it.
The worst RAPI gap during logins needs a controller: `test_smoke_chain.py::test_scenario_login_keeps_the_rapi_link_on_time`.

Only test PINs here (`482916`, `135790`, `000000`). Logs in `artifacts/auth/`. Switched on by NOVA_L2_HTTP=1.
"""
import json
import os
import re
import shutil
from pathlib import Path

import pytest

from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import Emu, HOSTNAME, STATION, http_request, wait_until

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

FIRST_PIN = "482916"
NEW_PIN = "135790"
WRONG_PIN = "000000"
JSON_CT = {"Content-Type": "application/json"}
# A connection that nobody takes: answered 200, `error` "tcp".
TLS_BODY = b'{"address":"10.0.2.1","port":1,"host":"tls.test","authority":0,"send":0,"read":0}'
HOOK_ROUTES = [
    ("POST", "/debug/stall", b'{"ms":100}'),
    ("POST", "/debug/hang", b""),
    ("POST", "/debug/panic", b""),
    ("POST", "/debug/deadline", b'{"mode":"off"}'),
    ("POST", "/debug/flash-churn", b'{"period_ms":0}'),
    ("POST", "/debug/config-delay", b'{"ms":0}'),
    ("POST", "/debug/history-hold", b'{"ms":0}'),
    ("POST", "/debug/heap-refuse", b'{"nth":0}'),
    ("POST", "/debug/tls", TLS_BODY),
    ("POST", "/debug/update-site", b'{"address":"10.0.2.1","port":1,"authority":1}'),
    ("POST", "/debug/button", b'{"hold_ms":0}'),
    ("POST", "/debug/ap-window", b'{"s":300}'),
    ("POST", "/debug/network-lost", b'{"s":0}'),
    ("POST", "/debug/stats-reset", b""),
    ("GET", "/debug/stats", b""),
    ("GET", "/debug/log", b""),
    ("GET", "/debug/rng?bytes=16", b""),
]
# Served with a session (hang and panic would end the unit; the gate runs before any route, `hooks::serve`).
HARMLESS = [r for r in HOOK_ROUTES if r[1] not in ("/debug/hang", "/debug/panic")]


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def chip() -> str:
    chip = os.environ.get("NOVA_L2_CHIP", "esp32s3")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    for tool in ("esp-emu", "cargo"):
        if shutil.which(tool) is None:
            _missing(f"{tool} not on PATH")
    return chip


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "auth"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _image(env: str, what: str) -> Path:
    path = Path(os.environ.get(env, ""))
    if not path.is_file():
        _missing(f"{what} not found: {path} (set {env})")
    return path


def _boot_unclaimed(chip: str, image: Path, workdir: Path, name: str) -> Emu:
    """A unit with no credentials record (unclaimed) on esp-emu's network."""
    nvs = nova_nvs_image(workdir, name, ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""], pin=False)
    emu = Emu(chip, copy_with_nvs(image, workdir, name, nvs), workdir / f"{name}.log", timeout_s=600)
    try:
        wait_until(lambda: http_request(emu.port, "GET", "/api/v1/info", timeout=5)[0] == 200, timeout_s=120,
                   what="HTTP on the station address")
    except BaseException:
        emu.stop()
        raise
    return emu


def post(emu: Emu, path: str, body: bytes, token: str | None = None):
    headers = {**JSON_CT, **({"Authorization": f"Bearer {token}"} if token else {})}
    return http_request(emu.port, "POST", path, headers=headers, body=body, timeout=30)


def claim(emu: Emu, pin: str, token: str | None = None, current: str | None = None):
    body = f'{{"new_pin":"{pin}"' + (f',"current_pin":"{current}"' if current else "") + "}"
    return post(emu, "/api/v1/auth/pin", body.encode(), token)


def login(emu: Emu, pin: str):
    return post(emu, "/api/v1/auth/login", f'{{"pin":"{pin}"}}'.encode())


def pin_status(emu: Emu) -> str:
    status, _, doc = http_request(emu.port, "GET", "/api/v1/state")
    assert status == 200, (status, doc)
    return doc["installer"]["pin_status"]


def code(answer) -> tuple[int, str | None]:
    status, _, doc = answer
    return status, (doc or {}).get("error", {}).get("code")


@pytest.fixture(scope="module")
def unit(chip, workdir):
    emu = _boot_unclaimed(chip, _image("NOVA_L2_IMAGE", "the test image"), workdir, "station")
    emu.tokens = []
    try:
        yield emu
    finally:
        emu.stop()


def test_scenario_claim_a_fresh_unit(unit):
    assert pin_status(unit) == "unclaimed"
    assert code(login(unit, FIRST_PIN)) == (409, "pin_not_set")
    status, _, doc = claim(unit, FIRST_PIN)
    assert (status, doc) == (200, {}), (status, doc)
    assert pin_status(unit) == "claimed"
    # Spec "Claim attempt on a claimed unit": 401 without a session, with or without current_pin.
    assert code(claim(unit, NEW_PIN)) == (401, "unauthorized")
    assert code(claim(unit, NEW_PIN, current=FIRST_PIN)) == (401, "unauthorized")


def test_scenario_login_change_and_logout(unit):
    status, headers, doc = login(unit, FIRST_PIN)
    assert status == 200, (status, doc)
    assert re.fullmatch(r"[0-9a-f]{32}", doc["token"]) and doc["idle_timeout_s"] == 600 \
        and doc["expires_in_s"] == 3600, doc
    assert headers.get("Cache-Control") == "no-store", headers
    first = doc["token"]
    unit.tokens.append(first)
    # A PIN change needs the session and the current PIN; it revokes every session.
    status, _, doc = claim(unit, NEW_PIN, token=first, current=FIRST_PIN)
    assert (status, doc) == (200, {}), (status, doc)
    assert code(post(unit, "/api/v1/auth/logout", b"{}", first)) == (401, "unauthorized")
    assert code(login(unit, FIRST_PIN)) == (401, "wrong_pin")
    status, _, doc = login(unit, NEW_PIN)
    assert status == 200, (status, doc)
    second = doc["token"]
    unit.tokens.append(second)
    assert second != first
    # Spec "Logout": the token gets 401 afterwards.
    status, _, doc = post(unit, "/api/v1/auth/logout", b"{}", second)
    assert (status, doc) == (200, {}), (status, doc)
    assert code(post(unit, "/api/v1/auth/logout", b"{}", second)) == (401, "unauthorized")


def test_scenario_fifth_wrong_pin(unit):
    """5 wrong PINs, then a 6th wrong one and the right one both get 429 with Retry-After (spec "Fifth wrong PIN";
    the lock is 30 s, so both come well inside it)."""
    for i in range(5):
        assert code(login(unit, WRONG_PIN)) == (401, "wrong_pin"), f"wrong PIN {i + 1}"
    for pin in (WRONG_PIN, NEW_PIN):
        status, headers, doc = login(unit, pin)
        assert status == 429 and doc["error"]["code"] == "locked_out", (status, doc)
        retry = int(headers["Retry-After"])
        assert 1 <= retry <= 30 and doc["error"]["retry_after_s"] == retry, (headers, doc)


def test_scenario_secrets_stay_out_of_the_log(unit):
    text = unit.log.read_text(errors="replace")
    assert "auth: login accepted, session opened" in text and "auth: PIN stored" in text, "auth log lines missing"
    for secret in (FIRST_PIN, NEW_PIN, *unit.tokens):
        assert secret not in text, "a PIN or a token is in the console log"


# --- the hook routes' installer-session gate (design D13, carry-over of task 5.2) ---------------------------------

@pytest.fixture(scope="module")
def gated(chip, workdir):
    emu = _boot_unclaimed(chip, _image("NOVA_L2_GATED_IMAGE", "the test image built with force-hook-gate"), workdir,
                          "gated")
    try:
        yield emu
    finally:
        emu.stop()


def hook(emu: Emu, method: str, path: str, body: bytes, token: str | None = None):
    headers = {**(JSON_CT if method == "POST" else {}), **({"Authorization": f"Bearer {token}"} if token else {})}
    return http_request(emu.port, method, path, headers=headers, body=body, timeout=30)


def test_scenario_hook_routes_need_an_installer_session(gated):
    for method, path, body in HOOK_ROUTES:
        assert code(hook(gated, method, path, body)) == (409, "pin_not_set"), path
    assert claim(gated, FIRST_PIN)[0] == 200
    for method, path, body in HOOK_ROUTES:
        assert code(hook(gated, method, path, body)) == (401, "unauthorized"), path
        assert code(hook(gated, method, path, body, token="0" * 32)) == (401, "unauthorized"), path
    status, _, doc = login(gated, FIRST_PIN)
    assert status == 200, (status, doc)
    token = doc["token"]
    for method, path, body in HARMLESS:
        status, _, doc = hook(gated, method, path, body, token)
        assert status == 200, (path, status, doc)
    assert post(gated, "/api/v1/auth/logout", b"{}", token)[0] == 200
    for method, path, body in HOOK_ROUTES:
        assert code(hook(gated, method, path, body, token)) == (401, "unauthorized"), path


def test_scenario_open_pages_open_no_hook_route(gated):
    """"The hook routes stay behind a session" (change `m3-settings-by-subject`, task 3.3): with the ten pages open,
    every `/debug/` route of a `force-hook-gate` image is still 401 without a token."""
    status, _, doc = login(gated, FIRST_PIN)  # claimed by the test above
    assert status == 200, (status, doc)
    pages = ["schedule", "solar", "shedding", "vehicle", "network", "mqtt", "measurements", "energy", "firmware",
             "display"]
    headers = {**JSON_CT, "Authorization": f"Bearer {doc['token']}"}
    status, _, doc = http_request(gated.port, "PUT", "/api/v1/installer/access", headers=headers, timeout=30,
                                  body=json.dumps({"open_pages": pages, "current_pin": FIRST_PIN}).encode())
    assert status == 200, (status, doc)
    assert http_request(gated.port, "GET", "/api/v1/info")[2]["open_pages"] == pages
    # The open pages do open their own routes, without a token.
    status, _, doc = http_request(gated.port, "GET", "/api/v1/installer/wake")
    assert (status, doc) == (200, {"wake_vehicle": False, "short_charge": False, "manual_start": False}), (status, doc)
    status, _, doc = http_request(gated.port, "GET", "/api/v1/installer/display-text")
    assert (status, doc) == (200, {"display_text": "controller", "off_at_rest": True}), (status, doc)
    for method, path, body in HOOK_ROUTES:
        assert code(hook(gated, method, path, body)) == (401, "unauthorized"), path
