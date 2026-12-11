"""L2: the AP password route of firmware/esp32 (change m1-firmware-integration, task 5.11, design D8, owner Q1;
spec `network` "Custom AP password"), on the esp32s3 `test` image booted in esp-emu alone (no relay, no simulator).

The whole scenario through the route, as an installer on the provisioning access point would do it: a claimed unit
with no stored network runs its access point with the default password; esp-emu's station joins it with that
password and the requests go through it (test_http.py). The installer logs in and stores a new password with
`PUT /api/v1/installer/ap-password`: 200 only once stored (the flash, read from the running machine with esp-emu's
`read-region`, holds it right after the answer), the warning `ap_password_default` stays until the restart. After
`POST /api/v1/installer/restart` the access point uses the new password: the station that knows only the default no
longer joins. The `nvs` partition read after the restart is booted again with a station that knows the new
password: it joins, and the state no longer carries the warning. `tools/nova-nvs inspect --secrets -` compares the
stored password with the one sent, without printing it; neither password appears in the firmware's log lines.

L2 evidence only (esp-emu's Wi-Fi model and a Python client). Test passwords and PIN only. Switched on by
NOVA_L2_HTTP=1 (ci-run.sh sets it for `nova` images), esp32s3 only. Logs in `artifacts/ap-password/`.
"""
import json
import os
import re
import shutil
import subprocess
import time
from pathlib import Path

import pytest

import nvs_support as nv
from nvs_support import REPO, TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import AP_ADDRESS, DEFAULT_AP_PSK, Emu, http_request_retry, wait_until
from test_network import _console

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

ROUTE = "/api/v1/installer/ap-password"
# A bench value, never a real password.
NEW_AP_PSK = "bench-ap-route-5"
JSON_CT = {"Content-Type": "application/json"}
BANNER = "nova-esp32 "
JOINED = "wifi: AP client joined"


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def image() -> Path:
    path = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not path.is_file():
        _missing(f"firmware image not found: {path} (set NOVA_L2_IMAGE)")
    for tool in ("esp-emu", "cargo"):
        if shutil.which(tool) is None:
            _missing(f"{tool} not on PATH")
    chip = os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in path.name else "esp32")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    return path


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "ap-password"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _ok(answer):
    return answer if answer[0] == 200 else None


def _state(emu: Emu) -> dict:
    status, _, doc = wait_until(lambda: _ok(http_request_retry(emu.port, "GET", "/api/v1/state", host=AP_ADDRESS)),
                                timeout_s=60, what="state over the access point")
    return doc


def _put(emu: Emu, body: bytes, token: str | None):
    headers = {**JSON_CT, **({"Authorization": f"Bearer {token}"} if token else {})}
    return http_request_retry(emu.port, "PUT", ROUTE, host=AP_ADDRESS, headers=headers, body=body, timeout=30)


def _stored_psk(nvs: Path, psk: str) -> str:
    """`ap_psk: matches|differs|absent` from nova-nvs, the password through stdin."""
    out = subprocess.run(["cargo", "run", "-q", "-p", "nova-nvs", "--", "inspect", str(nvs), "--secrets", "-"],
                         cwd=REPO, check=True, timeout=600, capture_output=True, input=f"ap_psk={psk}\n".encode())
    text = out.stdout.decode()
    assert psk not in text
    return re.search(r"ap_psk: (\w+)", text)[1]


def _dump_nvs(emu: Emu, out: Path) -> Path:
    offset, size = nv.nvs_row()
    emu.read_region(offset, size, out)
    return out


def test_scenario_custom_ap_password(image, workdir):
    """PUT over the access point, restart, then the new password only: see the module doc."""
    chip = "esp32s3"
    nvs = nova_nvs_image(workdir, "claimed-ap", [])
    flash = copy_with_nvs(image, workdir, "claimed-ap", nvs)
    emu = Emu(chip, flash, workdir / "route.log", ap_password=DEFAULT_AP_PSK, timeout_s=400, control=True)
    try:
        wait_until(lambda: _ok(http_request_retry(emu.port, "GET", "/api/v1/info", host=AP_ADDRESS)),
                   timeout_s=120, what="HTTP over the access point")
        assert "ap_password_default" in _state(emu)["warnings"]

        # Access control comes before the body: no session is 401, whatever the body.
        for body in (json.dumps({"ap_psk": NEW_AP_PSK}).encode(), b'{"ap_psk":"short"}'):
            status, _, doc = _put(emu, body, None)
            assert (status, doc["error"]["code"]) == (401, "unauthorized"), doc
        status, _, doc = http_request_retry(emu.port, "POST", "/api/v1/auth/login", host=AP_ADDRESS, headers=JSON_CT,
                                            body=json.dumps({"pin": TEST_PIN}).encode(), timeout=30)
        assert status == 200, doc
        token = doc["token"]
        status, _, doc = _put(emu, b'{"ap_psk":"7-chars"}', token)
        assert (status, doc["error"]) == (422, {"code": "invalid_field", "field": "ap_psk", "min": 8, "max": 63}), doc
        assert _stored_psk(_dump_nvs(emu, workdir / "refused.nvs"), NEW_AP_PSK) == "absent"

        status, _, doc = _put(emu, json.dumps({"ap_psk": NEW_AP_PSK}).encode(), token)
        assert (status, doc) == (200, {"restart_required": True}), doc
        # Stored before the answer; applied at the next restart only.
        assert _stored_psk(_dump_nvs(emu, workdir / "stored.nvs"), NEW_AP_PSK) == "matches"
        assert "ap_password_default" in _state(emu)["warnings"]

        banners = emu.log.read_text(errors="replace").count(BANNER)
        status, _, doc = http_request_retry(emu.port, "POST", "/api/v1/installer/restart", host=AP_ADDRESS,
                                            headers={**JSON_CT, "Authorization": f"Bearer {token}"}, body=b"{}")
        assert status == 202, doc
        wait_until(lambda: emu.log.read_text(errors="replace").count(BANNER) > banners, timeout_s=120,
                   what="the unit to restart")
        wait_until(lambda: "AP password is the default: false" in _after_restart(emu), timeout_s=60,
                   what="the wifi task with the stored password")
        wait_until(lambda: re.search(r"wifi: access point '[^']+' up \(WPA2\)", _after_restart(emu)), timeout_s=60,
                   what="the access point up again")
        # The station that knows only the default no longer joins (it joined within seconds before).
        time.sleep(20)
        assert JOINED not in _after_restart(emu), "a station joined with the default password after the restart"
        after = _dump_nvs(emu, workdir / "after.nvs")
        assert _stored_psk(after, NEW_AP_PSK) == "matches"
    finally:
        route_log = emu.stop()

    # The same partition with a station that knows the new password: it joins, the warning is gone.
    flash = copy_with_nvs(image, workdir, "custom-ap", after)
    emu = Emu(chip, flash, workdir / "custom.log", ap_password=NEW_AP_PSK, timeout_s=240)
    try:
        wait_until(lambda: _ok(http_request_retry(emu.port, "GET", "/api/v1/info", host=AP_ADDRESS)),
                   timeout_s=120, what="HTTP over the access point with the new password")
        doc = _state(emu)
        assert "ap_password_default" not in doc["warnings"], doc
        assert NEW_AP_PSK not in json.dumps(doc)
    finally:
        custom_log = emu.stop()
    assert JOINED in custom_log
    for text in (route_log, custom_log):
        # The chip's console only: esp-emu's own host lines name the password its station was given.
        assert NEW_AP_PSK not in _console(text), "the new password is in the console log"
        assert DEFAULT_AP_PSK not in "\n".join(l for l in text.splitlines() if "nova_esp32" in l)


def _after_restart(emu: Emu) -> str:
    text = emu.log.read_text(errors="replace")
    return text[text.rfind(BANNER):]
