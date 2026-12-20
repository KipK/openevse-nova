"""L2: the OTA test hooks and what they prove (change m1-ota, task 3.5; spec `firmware-update` "The switch never
damages the active boot entry", "Every written sector is read back"). esp-emu esp32s3, the `test` images A and B, one
unit with no controller (a Nova image needs no vehicle check), the `test-hooks` routes of `firmware/esp32/src/hooks.rs`:

- `POST /debug/ota-reset {"calls":N}` resets the chip once N flash calls of an update have completed;
- `POST /debug/ota-hold {"ms":M}` makes the switch wait M ms between its `otadata` erase and its write;
- `POST /debug/ota-flip {"armed":1}` flips one byte of a sector buffer after its write, before its read-back;
- `POST /debug/ota-fail {"fail":[...]}` fails the next switch or restore call of each listed class without running it
  (safety review 4.6 S1: the restore path).

Tests, in file order on one unit (A in `ota_0`, blank `otadata` that the bundled bootloader completes at its first
boot): "Read-back mismatch", "Power cut ..." at each call class (a reset between two calls: a cut inside a call is
not reproducible in the emulator), "Restart request during the switch", "Switch write fails after the otadata erase"
and "Restore of otadata fails". Every run that must not switch compares
`otadata` byte for byte before and after, and the previous image must be the one that boots.

Flash calls of one update of the image: one erase, four writes of 1 KiB and four read-backs per 4 KiB sector (the last
sector fewer), so the call numbers below follow from the image size; the hook logs the class of the call it stops at
and the test checks it against the one it aimed at. L2 evidence only (esp-emu, never hardware). Switched on by
NOVA_L2_HTTP=1; images as test_ota.py. Logs in `artifacts/ota-hooks/`.
"""
import os
import re
import shutil
import threading
import time
from pathlib import Path

import pytest

import nvs_support as nv
from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import HOSTNAME, STATION, Emu, http_request, wait_until
from test_ota import (BANNER, MARKED, OTADATA, SECTOR, SWITCHED, _auth, _erases, _image, _image_len, _info, _log,
                      _login, _otadata, curl_upload, OTA_0)
from test_reset import CONFIRMED, JSON, RESET

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")
WORKDIR = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "ota-hooks"
RESET_LINE = re.compile(r"hooks: OTA call (\d+) done \(([\w-]+), ok (\w+)\): resetting the chip")
BLANK = b"\xff" * SECTOR
RESTORED = "a switch call failed, otadata restored, nothing switched"
UNRESTORED = re.compile(r"^\s*(\d+) WARN\s+[\w:]+: ota: upload \d+: a switch call and its restore failed, treated as "
                        r"switched: restart now", re.M)
RESTART_REQUESTED = re.compile(r"^\s*(\d+) INFO\s+[\w:]+: restart: answer written or abandoned, restart requested",
                               re.M)


def _post(emu: Emu, path: str, body: str, headers: dict | None = None):
    return http_request(emu.port, "POST", path, headers={**JSON, **(headers or {})}, body=body.encode(), timeout=30)


@pytest.fixture(scope="module")
def images():
    if os.environ.get("NOVA_L2_CHIP", "esp32s3") != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    for tool in ("esp-emu", "cargo", "curl"):
        if shutil.which(tool) is None:
            pytest.skip(f"{tool} not on PATH")
    shutil.rmtree(WORKDIR, ignore_errors=True)
    WORKDIR.mkdir(parents=True)
    a_merged = _image("NOVA_L2_OTA_A", "nova-test-esp32s3-a.merged.bin")
    b = _image("NOVA_L2_OTA_B", "nova-test-esp32s3-b.bin")
    a_app = WORKDIR / "a.bin"
    raw = a_merged.read_bytes()[OTA_0:]
    a_app.write_bytes(raw[:_image_len(raw)])
    return {"a_merged": a_merged, "b": b, "a": a_app}


@pytest.fixture(scope="module")
def unit(images):
    nvs = nova_nvs_image(WORKDIR, "unit", ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""])
    flash = copy_with_nvs(images["a_merged"], WORKDIR, "unit", nvs)
    emu = Emu("esp32s3", flash, WORKDIR / "unit.log", timeout_s=4000, control=True)
    try:
        wait_until(lambda: http_request(emu.port, "GET", "/api/v1/info", timeout=5)[0] == 200, timeout_s=120,
                   what="HTTP")
        wait_until(lambda: "OTA slots, running ota_" in _log(emu), timeout_s=30, what="the published OTA state")
        yield emu
    finally:
        emu.stop()


def _hold_gone(emu: Emu) -> None:
    """The update hold is released with the latch (m2-ota-not-while-charging I3): the state lists no gate
    `firmware_update` within a snapshot period of the answer (the gate closes with no controller too)."""
    def gone() -> bool:
        status, _, doc = http_request(emu.port, "GET", "/api/v1/state", timeout=10)
        return status == 200 and "firmware_update" not in doc["closed_gates"] and doc.get("firmware_update") is None
    wait_until(gone, timeout_s=10, what="the update hold gone from the state", step_s=0.25)


def _suffix(emu: Emu) -> str:
    return _info(emu)["build"].rsplit(".", 1)[-1]


def _banners(emu: Emu) -> int:
    return _log(emu).count(BANNER)


def _back_up(emu: Emu, count: int, suffix: str) -> None:
    wait_until(lambda: _banners(emu) > count, timeout_s=120, what="the chip to reset")
    wait_until(lambda: _suffix(emu) == suffix, timeout_s=120, what=f"image {suffix} on the API")


def _slot_calls(image: bytes) -> int:
    """The flash calls that write the image: 9 per full sector (erase, 4 writes, 4 read-backs), 1 + 2 * chunks for
    the last."""
    full, rest = divmod(len(image), SECTOR)
    return full * 9 + (1 + 2 * -(-rest // 1024) if rest else 0)


def test_scenario_read_back_mismatch(unit, images):
    """A byte of the sector buffer is flipped after its write and before its read-back: the response is 503
    `storage_error`, `otadata` is byte-identical, the running image keeps running (no restart), and the update latch
    is released (the next upload gets its own answer, not 409)."""
    otadata, count = _otadata(unit, WORKDIR), _banners(unit)
    assert _post(unit, "/debug/ota-flip", '{"armed":1}')[0] == 200
    r = curl_upload(unit, images["b"], WORKDIR, token=_login(unit))
    assert (r["status"], r["code"]) == (503, "storage_error"), r
    assert "hooks: a byte of the sector buffer flipped before its read-back" in _log(unit)
    assert _otadata(unit, WORKDIR) == otadata and _banners(unit) == count
    assert _suffix(unit) == "a"
    _hold_gone(unit)
    bad = WORKDIR / "bad-magic.bin"
    bad.write_bytes(b"\x00" + images["b"].read_bytes()[1:])
    again = curl_upload(unit, bad, WORKDIR, token=_login(unit))
    assert (again["status"], again["code"]) == (422, "invalid_image"), again
    print(f"3.5 read-back mismatch: curl status {r['status']} {r['code']} after {r['total_s']:.1f} s, otadata identical")


@pytest.mark.parametrize("name,call", [("slot-erase", "1"), ("slot-write", "2"), ("slot-readback", "6"),
                                       ("mid-slot", "1000"), ("last-slot-call", "last"),
                                       ("otadata-erase", "last+1")])
def test_scenario_power_cut_before_the_otadata_write(unit, images, name, call):
    """The chip resets between two calls of an update (after the call numbered `call`): the next boot starts the
    previous image (A), `otadata` is byte-identical to what it was before the upload and the running slot is
    untouched. `otadata-erase` is the cut right after the switch's erase of the inactive entry: the active entry in the
    other sector still selects A."""
    image = images["b"].read_bytes()
    total = _slot_calls(image)
    n = {"last": total, "last+1": total + 1}.get(call) or int(call)
    expected = {1: "slot-erase", 2: "slot-write", 6: "slot-readback", total: "slot-readback",
                total + 1: "otadata-erase"}.get(n)
    otadata, count, start = _otadata(unit, WORKDIR), _banners(unit), len(_log(unit))
    running = unit.read_region(OTA_0, len(image), WORKDIR / "running-before.bin")
    assert _post(unit, "/debug/ota-reset", f'{{"calls":{n}}}')[0] == 200
    r = curl_upload(unit, images["b"], WORKDIR, token=_login(unit), timeout_s=80)
    _back_up(unit, count, "a")
    hit = RESET_LINE.search(_log(unit)[start:])
    assert hit and int(hit.group(1)) == n, f"the hook did not stop at call {n}: {hit}"
    if expected:
        assert hit.group(2) == expected, f"call {n} is {hit.group(2)}, expected {expected}"
    assert _otadata(unit, WORKDIR) == otadata, "otadata changed by an update that was cut"
    assert unit.read_region(OTA_0, len(image), WORKDIR / "running-after.bin") == running
    print(f"3.5 cut after call {n} ({hit.group(2)}): curl rc {r['rc']} status {r['status']}, previous image boots, "
          f"otadata identical")


def test_scenario_restart_request_during_the_switch(unit, images):
    """An installer restart is requested while the new `otadata` entry is between its erase and its read-back (the
    switch waits 8 s there): the restart waits for the read-back (no reset before it, the console shows the hold), and
    the next boot starts the new image (B)."""
    count = _banners(unit)
    assert _post(unit, "/debug/ota-hold", '{"ms":8000}')[0] == 200
    start = len(_log(unit))
    result: dict = {}
    t = threading.Thread(target=lambda: result.update(curl_upload(unit, images["b"], WORKDIR, token=_login(unit))))
    t.start()
    wait_until(lambda: "otadata erased by the switch, waiting 8000 ms" in _log(unit)[start:], timeout_s=200,
               what="the switch's hold", step_s=0.1)
    held_at = int(re.findall(r"^\s*(\d+) .*otadata erased by the switch", _log(unit)[start:], re.M)[-1])
    status, _, _ = http_request(unit.port, "POST", "/api/v1/installer/restart", headers={**JSON, **_auth(unit)},
                                body=b"{}", timeout=60)
    assert status == 202, status
    time.sleep(5)  # inside the hold
    assert _banners(unit) == count, "the unit restarted inside the switch's hold"
    t.join(timeout=120)
    assert result.get("status") == 202, result
    # The 202 can reach curl before the unit's console line reaches the log file: wait for the line.
    wait_until(lambda: SWITCHED.search(_log(unit)[start:]) is not None, timeout_s=30, what="the switched line",
               step_s=0.1)
    text = _log(unit)[start:]
    switched = SWITCHED.search(text)
    assert switched and int(switched.group(1)) - held_at >= 7500, "the switch did not wait for the hold"
    wait_until(lambda: _banners(unit) > count, timeout_s=120, what="the restart")
    after_hold = text.find("switched")
    reset_at = _log(unit)[start:].rfind(BANNER)
    assert reset_at > after_hold, "the restart came before the read-back"
    wait_until(lambda: _suffix(unit) == "b", timeout_s=120, what="image B after the restart")
    held = "restart: held while the image mark rewrites otadata" in _log(unit)[start:]
    print(f"3.5 restart during the switch: hold at {held_at} ms, switched at {switched.group(1)} ms, "
          f"restart held on OTADATA_REWRITE: {held}, B boots")
    assert held


def test_scenario_power_cut_after_the_otadata_write(unit, images):
    """The reset after the switch's write (call total+2) and after its read-back (total+3) leaves a complete entry:
    the next boot starts the NEW image. From B (confirmed first) the update goes to A."""
    wait_until(lambda: MARKED.search(_log(unit)[_log(unit).rfind(BANNER):]), timeout_s=90, what="B's mark")
    for call_after, expected in (("write", "otadata-write"), ("readback", "otadata-readback")):
        suffix_now = _suffix(unit)
        body = images["a"] if suffix_now == "b" else images["b"]
        want = "a" if suffix_now == "b" else "b"
        total = _slot_calls(body.read_bytes())
        n = total + (2 if call_after == "write" else 3)
        count = _banners(unit)
        assert _post(unit, "/debug/ota-reset", f'{{"calls":{n}}}')[0] == 200
        curl_upload(unit, body, WORKDIR, token=_login(unit), timeout_s=80)
        _back_up(unit, count, want)
        hit = RESET_LINE.findall(_log(unit))[-1]
        assert (int(hit[0]), hit[1]) == (n, expected), hit
        print(f"3.5 cut after call {n} ({hit[1]}): the new image {want} boots")
        wait_until(lambda: MARKED.search(_log(unit)[_log(unit).rfind(BANNER):]), timeout_s=90, what="the new image's mark")


def _confirmed(emu: Emu) -> None:
    """The running image takes an upload: the unit's first boot (blank `otadata`) or an image that logged its mark."""
    wait_until(lambda: _banners(emu) == 1 or MARKED.search(_log(emu)[_log(emu).rfind(BANNER):]), timeout_s=90,
               what="the running image confirmed")


def _other(emu: Emu, images) -> Path:
    return images["a"] if _suffix(emu) == "b" else images["b"]


def _nothing_switched(before: bytes, after: bytes) -> None:
    """`otadata` after a failed switch: at most the sector the switch erased changed, and it reads blank (the active
    entry, in the other sector, is byte-identical)."""
    changed = [i for i in (0, 1) if after[i * SECTOR:(i + 1) * SECTOR] != before[i * SECTOR:(i + 1) * SECTOR]]
    assert len(changed) <= 1, "both otadata sectors changed"
    assert all(after[i * SECTOR:(i + 1) * SECTOR] == BLANK for i in changed), "the erased sector is not blank"


@pytest.mark.parametrize("failed", ["otadata-write", "otadata-readback"])
def test_scenario_switch_write_fails_after_the_otadata_erase(unit, images, failed):
    """The switch's `otadata` write, or its read-back, fails after the erase (`ota-fail`): the firmware erases that
    sector again and reads it back blank, the response is 503 `storage_error`, nothing is switched (the active entry
    byte-identical), no restart follows, and the update latch is released (the next upload gets its own answer, 422,
    not 409 `update_in_progress` or 503 `busy`)."""
    _confirmed(unit)
    suffix, count, start = _suffix(unit), _banners(unit), len(_log(unit))
    otadata = _otadata(unit, WORKDIR)
    reply = _post(unit, "/debug/ota-fail", f'{{"fail":["{failed}"]}}')
    assert reply[0] == 200 and reply[2]["ota_fail_mask"] != 0, reply
    r = curl_upload(unit, _other(unit, images), WORKDIR, token=_login(unit))
    assert (r["status"], r["code"]) == (503, "storage_error"), r
    text = _log(unit)[start:]
    assert f"hooks: OTA call {failed} failed as asked, not run" in text
    assert RESTORED in text
    for restore in ("restore-erase", "restore-readback"):
        assert f"OTA call {restore} failed" not in text
    _nothing_switched(otadata, _otadata(unit, WORKDIR))
    time.sleep(5)  # past the 3000 ms a switched update would wait before its restart
    assert _banners(unit) == count and _suffix(unit) == suffix, "a restored switch restarted the unit"
    _hold_gone(unit)  # a restored switch releases the hold (m2-ota-not-while-charging 6.4, I3)
    bad = WORKDIR / "bad-magic.bin"
    bad.write_bytes(b"\x00" + images["b"].read_bytes()[1:])
    again = curl_upload(unit, bad, WORKDIR, token=_login(unit))
    assert (again["status"], again["code"]) == (422, "invalid_image"), again
    print(f"4.6 S1 {failed} failed: 503 storage_error after {r['total_s']:.1f} s, otadata restored, no restart, "
          f"the next upload answered {again['status']}")


def test_scenario_restore_of_otadata_fails(unit, images):
    """The switch's write fails and so does the restore's erase (`ota-fail`): the response is 503 `storage_error`, the
    update counts as switched, and the restart is requested at once. A factory reset while the switch runs (held 8 s
    between its erase and its write by `ota-hold`: the latch is `Switched` from before the erase and stays so on this
    outcome) is refused 503 `busy`. The erased sector is left blank, so the previous image boots again."""
    _confirmed(unit)
    suffix, count, start = _suffix(unit), _banners(unit), len(_log(unit))
    otadata = _otadata(unit, WORKDIR)
    assert _post(unit, "/debug/ota-hold", '{"ms":8000}')[0] == 200
    assert _post(unit, "/debug/ota-fail", '{"fail":["otadata-write","restore-erase"]}')[0] == 200
    result: dict = {}
    t = threading.Thread(target=lambda: result.update(curl_upload(unit, _other(unit, images), WORKDIR,
                                                                  token=_login(unit))))
    t.start()
    wait_until(lambda: "otadata erased by the switch, waiting 8000 ms" in _log(unit)[start:], timeout_s=200,
               what="the switch's hold", step_s=0.1)
    status, _, doc = http_request(unit.port, "POST", RESET, headers={**JSON, "Authorization": f"Bearer {_login(unit)}"},
                                  body=CONFIRMED,
                                  timeout=40)
    t.join(timeout=120)
    assert (status, (doc or {}).get("error", {}).get("code")) == (503, "busy"), (status, doc)
    assert (result.get("status"), result.get("code")) == (503, "storage_error"), result
    _back_up(unit, count, suffix)
    text = _log(unit)[start:]
    for call in ("otadata-write", "restore-erase"):
        assert f"hooks: OTA call {call} failed as asked, not run" in text
    unrestored = UNRESTORED.search(text)
    assert unrestored, "no unrestored outcome"
    asked = RESTART_REQUESTED.search(text, unrestored.start())
    assert asked and int(asked.group(1)) - int(unrestored.group(1)) < 1000, "the restart was not requested at once"
    assert "config: factory reset complete" not in text
    _nothing_switched(otadata, _otadata(unit, WORKDIR))
    print(f"4.6 S1 restore failed: upload 503 storage_error, factory reset 503 busy during the switch, restart "
          f"requested {int(asked.group(1)) - int(unrestored.group(1))} ms after the outcome, {suffix} boots again")
