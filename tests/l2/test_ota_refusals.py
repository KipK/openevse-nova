"""L2: refusals and foreign switches of the update route on the chain (change m1-ota, task 3.4; spec `firmware-update`
"The image is validated before the boot slot is switched", "Updates start only from a confirmed image", "Foreign
images need an explicit confirmation", "Foreign images are switched to only with no vehicle connected"). esp-emu
esp32s3, `test` image A on the chain of `test_reset.chain_unit` (the simulator behind nova-rapi-relay `--augment`;
its REST API plugs the vehicle, the relay's `cut` drops the link). One unit, tests in file order, the last one
switches it to the foreign image.

After every refusal `otadata` is read back through esp-emu's `read-region` and compared byte for byte with what it was
before; the refusals that must come before any erase also compare the partition erase counters of `/api/v1/info`. For
each refusal, what `curl` reports (status or reset, the time of the first answer byte) is printed (architecture re-pass
A6). The foreign image is image B under a `project_name` that is not Nova's, made here.

L2 evidence only. Switched on by NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1. Logs in `artifacts/ota-refusals/`.
"""
import os
import re
import struct
import threading
import time

import pytest

from ota_chain import (ARTIFACTS, ChainEmu, HOLD_PROVEN, NOTE_BOOT, NOTE_CHANGE, NOTE_WORDS, banners, chain_ota_unit,
                       control_frames, last_note, login_token, ota_images, otadata_now, park_vehicle, post_json,
                       relay_state,
                       run_upload, sim_state, start_charge, state_doc, wait_charging, wait_confirmed, wait_confirmed_boot, wake_controller,
                       build_suffix, _log)
from test_http import STATION, http_request, wait_until
from test_ota import (BANNER, OTA_0, OTA_1, _erases, _image, _otadata, _raw_upload,
                      _read_answer, _seal, _segments, curl_upload)
from test_reset import _sim, _state, chain_unit
from test_scenarios import _wait_state
from test_smoke_chain import _control
from test_stream_heap import _connect

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]
WORKDIR = ARTIFACTS / "ota-refusals"
CONFIRM = "?confirm=foreign-image"
PROJECT_AT, PROJECT_LEN = 80, 32  # the `project_name` field of `esp_app_desc_t`, in the file


@pytest.fixture(scope="module")
def images():
    return ota_images(WORKDIR)


@pytest.fixture(scope="module")
def foreign():
    """Image B under another project name: what makes an image foreign. It runs as image B does."""
    body = bytearray(_image("NOVA_L2_OTA_B", "nova-test-esp32s3-b.bin").read_bytes())
    body[PROJECT_AT:PROJECT_AT + PROJECT_LEN] = b"another-firmware".ljust(PROJECT_LEN, b"\0")
    WORKDIR.mkdir(parents=True, exist_ok=True)
    path = WORKDIR / "foreign.bin"
    path.write_bytes(_seal(body))
    return path


@pytest.fixture(scope="module")
def unit(images):
    with chain_ota_unit(images, WORKDIR / "unit") as emu:
        yield emu


def _snapshot(emu: ChainEmu) -> tuple[bytes, dict, int]:
    return otadata_now(emu), _erases(emu), banners(emu)


def _refused(emu: ChainEmu, before: tuple[bytes, dict, int], r: dict, status: int, code: str, *,
             erased: bool = False) -> None:
    """The refusal's answer, `otadata` byte-identical, no restart; and no flash erase when `erased` is False."""
    assert (r["status"], r["code"]) == (status, code), r
    otadata, erases, count = before
    assert otadata_now(emu) == otadata, "otadata changed by a refused upload"
    assert banners(emu) == count, "the unit restarted"
    if not erased:
        assert _erases(emu) == erases, f"a refusal that must come first erased flash: {erases} -> {_erases(emu)}"


def _plug(emu: ChainEmu, what: str) -> None:
    """`disconnect` (state A), `connect` (B) or `charge` (C) on the simulator, then wait for Nova to show it."""
    kinds = {"disconnect": "disconnected", "connect": "connected", "charge": "charging"}
    paths = {"disconnect": ["/api/ev/disconnect"], "connect": ["/api/ev/connect"],
             "charge": ["/api/ev/connect", "/api/ev/request_charge"]}
    for path in paths[what]:
        _sim(emu.unit["sim_http"], "POST", path)
    _wait_state(emu.unit, lambda s: s["status"]["kind"] == kinds[what] and s["link"] == "up",
                f"the vehicle {what}", 120)
    time.sleep(2)  # a poll or two more: the reading the checks use is the latest one


def _unplug_and_save(emu: ChainEmu) -> None:
    """Unplug the vehicle, then wait until the closed session is in flash. The save comes two readings after the
    unplug, or 60 s after the save before it, and borrows about 20 KB of heap: the reserve of an upload without a hold
    does not fit next to it, and the upload gets 503. Only for a session the flash does not hold yet: an unplug that
    changes nothing in the record writes nothing."""
    start = len(_log(emu))
    _plug(emu, "disconnect")
    wait_until(lambda: "config: store Energy ok=true" in _log(emu)[start:], timeout_s=90, what="the closed session saved")


def _other(emu: ChainEmu, images: dict):
    return images["b"] if build_suffix(emu) == "a" else images["a"]


def test_scenario_foreign_upload_during_a_store(images, foreign):
    """A confirmed foreign image posted while the config task stores a record, a page open beside it: the read cache of
    the store holds about 21 KB, the upload waits for it and is accepted. On a unit of its own, aged so that the store
    collects and lasts, its Firmware page open: with a PIN, its hash would have to end before the store does."""
    with chain_unit(images["a_merged"], WORKDIR / "store", emu_timeout="1200s",
                    nvs_args=("--aged-for-installer-ma", "20000", "--open-pages", "firmware")) as chained:
        emu = ChainEmu(chained)
        wait_confirmed(emu)
        _plug(emu, "disconnect")  # so soon after the boot, no session to save
        page = _connect(emu.port, STATION)
        start = len(_log(emu))
        put = threading.Thread(target=lambda: http_request(
            emu.port, "PUT", "/api/v1/installer/limits", timeout=120,
            headers={"Content-Type": "application/json", **chained["auth"]},
            body=b'{"max_current_ma": 20000, "phases": 1}'))
        put.start()
        wait_until(lambda: "config: store Installer begins" in _log(emu)[start:], timeout_s=60, what="the store",
                   step_s=0.02)
        r = curl_upload(emu, foreign, WORKDIR, token=None, pin=False, query=CONFIRM)
        put.join(timeout=120)
        page.close()
        text = _log(emu)[start:]
        assert r["status"] == 202 and r["doc"]["foreign"] is True, r

        def at(line: str) -> int:
            return int(re.search(rf"^\s*(\d+) .*{line}", text, re.M).group(1))

        asked = at(r"ota: upload \d+: hold not proven")
        begins, ends = at("config: store Installer begins"), at("config: store Installer ok=true")
        assert begins <= asked <= ends, f"the upload did not meet the store: nothing tested ({begins}, {asked}, {ends})"
        assert "ota: waits for the heap" in text, "the store left enough: nothing tested"


def test_scenario_upload_right_after_an_ota_boot(unit, images):
    """An update A -> B, then a new upload within 30 s of B's boot: 409 `image_not_confirmed`, `otadata` unchanged
    (still the entry B invalidated early in its boot); after the mark a new upload is admitted again (the later tests
    of this file rely on it)."""
    park_vehicle(unit)  # an upload is refused while a charge runs (m2-ota-not-while-charging)
    count = banners(unit)
    r = curl_upload(unit, images["b"], WORKDIR, token=login_token(unit))
    assert r["status"] == 202, r
    wait_until(lambda: banners(unit) > count and build_suffix(unit) == "b", timeout_s=120, what="B's API")
    before = _snapshot(unit)
    boot = _log(unit).rfind(BANNER)
    r = curl_upload(unit, images["a"], WORKDIR, token=login_token(unit))
    refused_at = len(_log(unit)) > boot
    _refused(unit, before, r, 409, "image_not_confirmed")
    assert "image: running slot marked valid" not in _log(unit)[boot:], "the refusal came after the mark: not within 30 s"
    assert refused_at
    wait_confirmed_boot(unit, count, "b")
    # No charge: the refusals below that are not about a charge need an upload that passes the admission (the hand-over
    # of the update above leaves the controller asleep for about 35 s, which admits too).
    park_vehicle(unit)


def test_scenario_one_corrupted_byte(unit, images):
    """A valid image with one byte flipped inside a segment: 422 `invalid_image` (`checksum` or `sha256`, found at the
    end of the body), `otadata` unchanged, the running image keeps running."""
    data = bytearray(_other(unit, images).read_bytes())
    segment = _segments(bytes(data))[0]
    data[segment[0] + 8 + segment[2] // 2] ^= 0x01
    path = WORKDIR / "corrupted.bin"
    path.write_bytes(bytes(data))
    before = _snapshot(unit)
    r = curl_upload(unit, path, WORKDIR, token=login_token(unit))
    _refused(unit, before, r, 422, "invalid_image", erased=True)
    assert r["doc"]["error"]["reason"] in ("checksum", "sha256"), r["doc"]


def test_scenario_truncated_image(unit, images):
    """A valid image cut at 600,000 B and sent with its own Content-Length: 422 `invalid_image`; and a client that
    promises the whole image, sends half and closes: no answer is possible, `otadata` unchanged, the update latch is
    released (a new upload gets its own refusal, not 409 `update_in_progress`)."""
    data = _other(unit, images).read_bytes()
    path = WORKDIR / "truncated.bin"
    path.write_bytes(data[:600_000])
    before = _snapshot(unit)
    r = curl_upload(unit, path, WORKDIR, token=login_token(unit))
    _refused(unit, before, r, 422, "invalid_image", erased=True)
    print(f"3.4 truncated image: reason {r['doc']['error'].get('reason')}")
    start = len(_log(unit))
    s = _raw_upload(unit, login_token(unit), len(data))
    s.sendall(data[:len(data) // 2])
    s.close()
    # esp-emu's network hands the guest the bytes already accepted at its own pace (about 40 KB/s), then the FIN: the
    # body ends for the firmware when the guest has read them (not an idle timeout).
    wait_until(lambda: "the body stopped at" in _log(unit)[start:], timeout_s=90, what="the body to stop")
    bad = WORKDIR / "bad-magic.bin"
    bad.write_bytes(b"\x00" + data[1:])
    again = curl_upload(unit, bad, WORKDIR, token=login_token(unit))
    assert (again["status"], again["code"]) == (422, "invalid_image"), again
    assert _otadata(unit, WORKDIR) == before[0] and banners(unit) == before[2]


def test_scenario_image_for_another_chip(unit, images):
    """The same image with the chip id of the ESP32 in its header (resealed so the checksum and the digest hold): 422
    `invalid_image` with reason `chip`, sent before any flash erase."""
    data = _other(unit, images).read_bytes()
    last = _segments(data)[-1]
    body = bytearray(data[:last[0] + 8 + last[2]])
    body[12:14] = struct.pack("<H", 0)
    path = WORKDIR / "other-chip.bin"
    path.write_bytes(_seal(body))
    before = _snapshot(unit)
    r = curl_upload(unit, path, WORKDIR, token=login_token(unit))
    _refused(unit, before, r, 422, "invalid_image")
    assert r["doc"]["error"]["reason"] == "chip", r["doc"]


def test_scenario_upstream_image_without_confirmation(unit, foreign):
    """The foreign image without `confirm=foreign-image`: 409 `confirmation_required`, no sector erased."""
    before = _snapshot(unit)
    r = curl_upload(unit, foreign, WORKDIR, token=login_token(unit))
    _refused(unit, before, r, 409, "confirmation_required")


def test_scenario_foreign_image_during_a_charge(unit, foreign):
    """A vehicle charges (state C): the confirmed foreign image gets 409 `vehicle_connected`, nothing erased, the
    charge continues. Since `m2-ota-not-while-charging` the admission refuses an upload during a charge whatever it
    carries, so the answer is 409 `charge_in_progress` (the check comes before the foreign identification); the
    `vehicle_connected` of the foreign final check is read in B and A by the tests that follow."""
    wake_controller(unit)
    start_charge(unit)
    before = _snapshot(unit)
    r = curl_upload(unit, foreign, WORKDIR, token=login_token(unit), query=CONFIRM)
    _refused(unit, before, r, 409, "charge_in_progress")
    assert _state(unit.port)["status"]["kind"] == "charging"


def test_scenario_vehicle_connected_but_not_charging(unit, foreign):
    """State B: 409 `vehicle_connected`, nothing erased."""
    _sim(unit.unit["sim_http"], "POST", "/api/ev/disconnect")
    _plug(unit, "connect")
    before = _snapshot(unit)
    r = curl_upload(unit, foreign, WORKDIR, token=login_token(unit), query=CONFIRM)
    _refused(unit, before, r, 409, "vehicle_connected")


def test_scenario_link_down_before_a_foreign_upload(unit, foreign):
    """The relay cuts the link while no vehicle is plugged (state A): the confirmed foreign image gets 409
    `controller_state_unknown` (a stale or missing reading is never "no vehicle"), nothing erased."""
    _plug(unit, "disconnect")
    assert _control(unit.unit["relay_ctl"], "cut 40") == "ok"
    _wait_state(unit.unit, lambda s: s["link"] == "down", "the link down", 30)
    before = _snapshot(unit)
    r = curl_upload(unit, foreign, WORKDIR, token=login_token(unit), query=CONFIRM)
    _refused(unit, before, r, 409, "controller_state_unknown")
    _wait_state(unit.unit, lambda s: s["link"] == "up", "the link back", 120)


def test_scenario_vehicle_plugged_in_during_a_foreign_upload(unit, foreign):
    """State A at the start; the confirmed foreign upload (rate limited to about 25 s) is joined by a plugged vehicle
    10 s in: when the last byte arrives the final check refuses, 409 `vehicle_connected`, `otadata` unchanged, no
    restart."""
    _plug(unit, "disconnect")
    before = _snapshot(unit)
    result = run_upload(unit, foreign, login_token(unit), query=CONFIRM, extra=("--limit-rate", "48k"))
    time.sleep(10)
    _sim(unit.unit["sim_http"], "POST", "/api/ev/connect")
    result["_thread"].join(timeout=300)
    _refused(unit, before, result, 409, "vehicle_connected", erased=True)
    print(f"3.4 vehicle plugged mid-upload: curl total {result['total_s']:.1f} s")
    _unplug_and_save(unit)  # the next test uploads at once


def test_scenario_link_down_during_a_foreign_upload(unit, foreign):
    """State A; the relay cuts the link 8 s into the upload and keeps it cut past the last byte: the final check has no
    reading, 409 `controller_state_unknown`, nothing switched, no restart."""
    wait_until(lambda: _state(unit.port)["link"] == "up", timeout_s=60, what="the link")
    before = _snapshot(unit)
    result = run_upload(unit, foreign, login_token(unit), query=CONFIRM, extra=("--limit-rate", "48k"))
    time.sleep(8)
    assert _control(unit.unit["relay_ctl"], "cut 60") == "ok"
    result["_thread"].join(timeout=300)
    _refused(unit, before, result, 409, "controller_state_unknown", erased=True)
    _wait_state(unit.unit, lambda s: s["link"] == "up", "the link back", 150)


def test_scenario_foreign_confirmed_upload_carrying_a_nova_image(unit, images):
    """A Nova image posted with `confirm=foreign-image` takes no hold (spec "Foreign-confirmed uploads take no hold"): the
    state lists no gate and the controller is never paused (no run-state frame, the full heap reserve in the log) while it is
    received; a vehicle plugged in 10 s into it makes the final check refuse, 409 `vehicle_connected`, nothing
    switched, no restart (the no-vehicle final check applies whatever image the upload carries)."""
    _plug(unit, "disconnect")
    before = _snapshot(unit)
    start = len(_log(unit))
    body = _other(unit, images)
    result = run_upload(unit, body, login_token(unit), query=CONFIRM, extra=("--limit-rate", "48k"))
    time.sleep(10)
    doc = state_doc(unit)
    assert doc["firmware_update"] and "firmware_update" not in doc["closed_gates"], doc
    assert sim_state(unit) == 1, "the controller was paused by a foreign-confirmed upload"
    _sim(unit.unit["sim_http"], "POST", "/api/ev/connect")
    result["_thread"].join(timeout=300)
    _refused(unit, before, result, 409, "vehicle_connected", erased=True)
    text = _log(unit)[start:]
    proof = HOLD_PROVEN.search(text)
    # (a `$SB` can appear: the unit's own boot-lock release, 30 s after its boot, is not a pause.)
    paused = [f for f in control_frames(text) if f[1] in ("FS", "FE")]
    assert not paused and proof and proof.group(3) == "not proven, full", (control_frames(text), text[-600:])
    assert sim_state(unit) == 2
    _plug(unit, "disconnect")


def test_scenario_foreign_confirmed_switch_leaves_no_note(unit, images):
    """No vehicle: a Nova image posted with `confirm=foreign-image` passes the final check, switches and restarts; a switch
    without a hold has no note (m2-pause-across-restart D5): the old image never sets one after it, the Nova image it
    carries finds three zero words and logs `boot: hand-over note none`."""
    _plug(unit, "disconnect")
    count, start = banners(unit), len(_log(unit))
    body = _other(unit, images)
    r = curl_upload(unit, body, WORKDIR, token=login_token(unit), query=CONFIRM)
    assert r["status"] == 202, r
    wait_until(lambda: banners(unit) > count, timeout_s=240, what="the restart")
    old = _log(unit)[start:]
    old = old[:old.find(BANNER)]
    assert last_note(old) in (None, "clear"), NOTE_CHANGE.findall(old)
    wait_until(lambda: NOTE_BOOT.search(_log(unit)[_log(unit).rfind(BANNER):]), timeout_s=120, what="the boot's note line")
    boot = NOTE_BOOT.search(_log(unit)[_log(unit).rfind(BANNER):])
    assert boot.group(2) == "none", boot.group(0)
    assert NOTE_WORDS.findall(_log(unit)[start:]) == ["none"], NOTE_WORDS.findall(_log(unit)[start:])
    print(f"5.4 foreign-confirmed switch: {boot.group(0).strip()}")
    wait_confirmed_boot(unit, count, "b" if body.name.endswith("b.bin") else "a")


def test_scenario_upstream_image_with_confirmation(unit, foreign):
    """No vehicle (state A), link up: the confirmed foreign image is written, validated and switched: 202 with
    `foreign: true`, the unit restarts and the foreign image boots (its banner on the console); `otadata` now holds a
    new entry for the other slot, and the image range holds the foreign image."""
    _plug(unit, "disconnect")
    before_otadata = _otadata(unit, WORKDIR)
    slot = OTA_1 if build_suffix(unit) == "a" else OTA_0
    count = banners(unit)
    r = curl_upload(unit, foreign, WORKDIR, token=login_token(unit), query=CONFIRM)
    assert r["status"] == 202 and r["doc"]["foreign"] is True, r
    print(f"3.4 foreign switch: {r['doc']}, curl total {r['total_s']:.1f} s")
    wait_until(lambda: banners(unit) > count, timeout_s=180, what="the foreign image's banner")
    image = foreign.read_bytes()
    flash = unit.read_region(slot, len(image), WORKDIR / "slot.bin")
    assert flash == image, "the target slot does not hold the foreign image"
    assert _otadata(unit, WORKDIR) != before_otadata
