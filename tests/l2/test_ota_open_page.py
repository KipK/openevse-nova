"""L2: the update route with the Firmware page open (change m3-settings-by-subject, task 3.3; design D7: no session and
no `Nova-Installer-Pin`, every check of the image and of the charger unchanged). esp-emu esp32s3, `test` image A on the
chain of `test_reset.chain_unit`, images A, B and the foreign one as `test_ota_refusals.py`. One unit, tests in file
order: the charge is running at the start; the last test switches it to the foreign image. The protected page is what
the other test_ota*.py files run.

The module starts once Nova has released the controller's boot lock (`$SB`, about 30 s after the boot): without it an
update leaves no hand-over note (tests/l2/README.md, "Oracles of the note"), so the new image would leave the
controller asleep, held as a user pause.

L2 evidence only. Switched on by NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1. Logs in `artifacts/ota-open-page/`.
"""
import json
import os
import socket

import pytest

from nvs_support import TEST_PIN
from ota_chain import (ARTIFACTS, NOTE_BOOT, ChainEmu, after_last_banner, banners, build_suffix, chain_ota_unit,
                       hold_in_state, login_token, ota_images, otadata_now, park_vehicle, run_upload, state_doc,
                       wait_confirmed_boot, wait_lock_released, wait_status, _log)
from test_http import STATION, http_request, wait_until
from test_ota import ROUTE, curl_upload
from test_ota_refusals import CONFIRM, _other, _refused, _snapshot, _unplug_and_save, foreign  # noqa: F401 (fixture)

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]
WORKDIR = ARTIFACTS / "ota-open-page"
# What a page that asks for nothing does not look at: a token that is no session, and a wrong password.
STALE = ("-H", f"Authorization: Bearer {'0' * 32}", "-H", "Nova-Installer-Pin: MDAwMDAw")


@pytest.fixture(scope="module")
def images():
    return ota_images(WORKDIR)


def _set_pages(emu: ChainEmu, token: str, pages: list[str]) -> None:
    body = json.dumps({"open_pages": pages, "current_pin": TEST_PIN}).encode()
    headers = {"Content-Type": "application/json", "Authorization": f"Bearer {token}"}
    status, _, doc = http_request(emu.port, "PUT", "/api/v1/installer/access", headers=headers, body=body, timeout=30)
    assert status == 200, (status, doc)


def _open_pages(emu: ChainEmu) -> list[str]:
    return http_request(emu.port, "GET", "/api/v1/info", timeout=10)[2]["open_pages"]


@pytest.fixture(scope="module")
def unit(images):
    with chain_ota_unit(images, WORKDIR / "unit") as emu:
        wait_lock_released(emu, timeout_s=120)  # before the first hold pauses the charge (module docstring)
        _set_pages(emu, login_token(emu), ["schedule", "firmware"])
        assert _open_pages(emu) == ["schedule", "firmware"]
        yield emu


def _upload(emu: ChainEmu, body, **kw) -> dict:
    """An upload with no session and no password."""
    return curl_upload(emu, body, WORKDIR, token=None, pin=False, **kw)


def test_scenario_open_page_upload_during_a_charge(unit, images):
    """"A vehicle charges": on the open page too, 409 `charge_in_progress`, nothing erased or switched."""
    wait_status(unit, ("charging",), "the charge")
    before = _snapshot(unit)
    _refused(unit, before, _upload(unit, images["b"]), 409, "charge_in_progress")
    assert state_doc(unit)["status"]["kind"] == "charging", state_doc(unit)["status"]


def test_scenario_open_page_foreign_image_asks_the_confirmation_and_no_vehicle(unit, foreign):  # noqa: F811
    """"A foreign image on an open page": without `confirm=foreign-image` 409 `confirmation_required`; confirmed, with
    a vehicle connected, 409 `vehicle_connected`; nothing erased either time."""
    park_vehicle(unit)
    before = _snapshot(unit)
    _refused(unit, before, _upload(unit, foreign), 409, "confirmation_required")
    _refused(unit, before, _upload(unit, foreign, query=CONFIRM), 409, "vehicle_connected")


def test_scenario_open_page_client_gone_releases_the_hold(unit, images):
    """The client of an upload without a session leaves after 300,000 B: the hold is released, `otadata` unchanged, no
    restart."""
    park_vehicle(unit)
    otadata, count = otadata_now(unit), banners(unit)
    data = _other(unit, images).read_bytes()
    s = socket.create_connection(("127.0.0.1", unit.port), timeout=60)
    s.sendall((f"POST {ROUTE} HTTP/1.1\r\nHost: {STATION}\r\nContent-Type: application/octet-stream\r\n"
               f"Content-Length: {len(data)}\r\n\r\n").encode())
    s.sendall(data[:300_000])
    hold_in_state(unit)
    wait_until(lambda: (state_doc(unit).get("firmware_update") or {}).get("received_bytes", 0) >= 290_000, timeout_s=60,
               what="300,000 B received", step_s=0.25)
    s.close()
    wait_until(lambda: "firmware_update" not in state_doc(unit)["closed_gates"], timeout_s=20, what="the hold released",
               step_s=0.25)
    assert state_doc(unit).get("firmware_update") is None
    assert otadata_now(unit) == otadata and banners(unit) == count


def test_scenario_page_closed_during_an_upload(unit, images):
    """"Page closed during an upload": a Nova image sent with no session (a stale token and a wrong password in the
    headers are not looked at) goes on after the page is closed, while another upload is 401; it is accepted and
    boots. The closed choice is there after the update, and the new image takes over the pause of the update and ends
    it."""
    park_vehicle(unit)
    wait_status(unit, ("connected",), "the pause of the upload before ended")
    token = login_token(unit)
    body = _other(unit, images)
    suffix = "b" if body.name.endswith("b.bin") else "a"
    count = banners(unit)
    result = run_upload(unit, body, None, pin=False, extra=(*STALE, "--limit-rate", "24k"))
    wait_until(lambda: (state_doc(unit).get("firmware_update") or {}).get("received_bytes", 0) >= 100_000, timeout_s=60,
               what="100,000 B received", step_s=0.25)
    _set_pages(unit, token, ["schedule"])
    assert _open_pages(unit) == ["schedule"]
    r = _upload(unit, body)
    assert (r["status"], r["code"]) == (401, "unauthorized") or r["rc"] in (52, 55, 56), r
    assert result["_thread"].is_alive(), "the first upload ended before the second one was refused"
    result["_thread"].join(timeout=300)
    assert result["status"] == 202 and result["doc"]["foreign"] is False, result
    wait_confirmed_boot(unit, count, suffix)
    assert build_suffix(unit) == suffix
    assert _open_pages(unit) == ["schedule"]
    note = NOTE_BOOT.search(after_last_banner(unit))
    assert note and note.group(2) == "valid", note
    wait_status(unit, ("connected",), "the pause handed over ended", 150)


def test_scenario_open_page_foreign_image_accepted(unit, foreign):  # noqa: F811
    """"A foreign image on an open page", accepted: confirmed and with no vehicle, without a session or a password:
    202 `foreign: true`, and the foreign image boots."""
    _set_pages(unit, login_token(unit), ["schedule", "firmware"])
    _unplug_and_save(unit)
    start = len(_log(unit))
    r = _upload(unit, foreign, query=CONFIRM)
    assert r["status"] == 202 and r["doc"]["foreign"] is True, r
    wait_until(lambda: "fw-nostd" in _log(unit)[start:], timeout_s=180, what="the foreign image's banner")
