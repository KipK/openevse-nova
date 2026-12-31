"""L2: the update hold on the chain (change m2-ota-not-while-charging, tasks 6.2 to 6.5, 6.10 and 6.12; spec
`firmware-update` "A Nova update holds the charger paused", "The update hold is released on every end before the
switch", "An upload waits for a proof of its hold", "Foreign-confirmed uploads take no hold", "Crash during an
upload"; design D2 to D4, D7, I1, I3, I5, I8, I10, I11; the crash as m2-pause-across-restart 5.4 has it, its D5). esp-emu esp32s3, the `test` images A and B on the chain of
`test_reset.chain_unit` (the simulator behind nova-rapi-relay `--augment`, its REST API plugs and unplugs the vehicle,
the relay's `cut` drops the link). One unit, tests in file order; uploads that must not switch carry a flipped last
byte (every sector is erased, written and read back, then 422 `sha256`, test_ota_timing.py `_off_run`).

Simulator limits (design A20, R5), never asserted here: a plug-in while the controller sleeps raises no vehicle flag
0x0100, the sleep survives `$FR`, and no button or timer wakes it. The controller's state is read from the simulator's
REST status (`state` 254 = asleep). The relay log of the whole module is checked last for forbidden frames (I10).

L2 evidence only (esp-emu, never hardware). Switched on by NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1.
Logs in `artifacts/ota-hold/`.
"""
import os
import re
import socket
import threading
import time
from pathlib import Path

import pytest

import test_ota
from ota_chain import (ARTIFACTS, FORBIDDEN_FRAME, GATES_EVENT, HOLD_PROVEN, LINK_UP, NOTE_BOOT, NOTE_WORDS,
                       REFUSED_LINE, STATUS_EVENT, UPLOAD_STARTED, VERIFIED, ChainEmu, banners, bad_sha_image, build_suffix,
                       chain_ota_unit, control_frames, forbidden_frames, gate_open_after, hold_in_state, login_token,
                       ota_images, otadata_now, park_vehicle, post_json, relay_state, relay_text, run_upload,
                       sim_post, sim_state, sim_status, start_charge, state_doc, tx_stamps, uptime_ms,
                       wait_charging, wait_confirmed, wait_confirmed_boot, wait_lock_released, wait_log, wait_status,
                       last_note, nova_pause_until, _log)
from test_http import http_request, wait_until
from test_ota import _erases, _raw_upload, _read_answer, curl_upload
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]
WORKDIR = ARTIFACTS / "ota-hold"
DWELL_MS = 30_000  # the resume dwell, and the minimum off time (design A3)
# The dwell runs from the control turn that reopens the gate; its console line is stamped a moment later (1 ms seen in the
# nightlies 51042380680 and 51051842480).
STAMP_LAG_MS = 5
ASLEEP = 254


@pytest.fixture(scope="module")
def images():
    return ota_images(WORKDIR)


@pytest.fixture(scope="module")
def unit(images):
    with chain_ota_unit(images, WORKDIR / "unit") as emu:
        yield emu


def _other(emu: ChainEmu, images: dict) -> Path:
    return images["b"] if build_suffix(emu) == "a" else images["a"]


def _bad(emu: ChainEmu, images: dict) -> Path:
    return bad_sha_image(_other(emu, images), WORKDIR)


def _ready(emu: ChainEmu, plugged: bool = True) -> None:
    """A confirmed image, no charge running, the controller awake with the vehicle connected (B) or not (A): the state
    a held upload starts from. Waits out the dwell of an earlier release so that `$FE` has been sent."""
    wait_confirmed(emu)
    sim_post(emu, "/api/ev/connect" if plugged else "/api/ev/disconnect")
    sim_post(emu, "/api/ev/stop_charge")
    wait_until(lambda: sim_state(emu) == (2 if plugged else 1), timeout_s=150, what="the controller awake", step_s=1.0)
    wait_status(emu, ("connected",) if plugged else ("disconnected",), "the state to follow", 60)
    wait_lock_released(emu)  # a boot-locked controller would give no hand-over note


def _wait_ended(result: dict, timeout_s: float = 400) -> dict:
    result["_thread"].join(timeout=timeout_s)
    assert not result["_thread"].is_alive(), "the upload did not end"
    return result


def _released(emu: ChainEmu, start: int) -> int:
    """The gate `firmware_update` reopened: the state no longer lists it (within the snapshot period) and the console's
    `Gates` event says so. Returns that event's guest ms."""
    wait_until(lambda: "firmware_update" not in state_doc(emu)["closed_gates"], timeout_s=10,
               what="the hold gone from the state", step_s=0.25)
    at = wait_until(lambda: gate_open_after(_log(emu)[start:], 0), timeout_s=10, what="the Gates event", step_s=0.25)
    return at


def _first_fe_after(emu: ChainEmu, start: int, after_ms: int, timeout_s: float = 150) -> int:
    def found():
        return next((ms for ms, body in control_frames(_log(emu)[start:]) if body == "FE" and ms >= after_ms), None)
    return wait_until(found, timeout_s=timeout_s, what="Nova's `$FE` after the release", step_s=1.0)


# ---- 6.2 ---------------------------------------------------------------------------------------------------------

def test_scenario_vehicle_connected_but_not_charging(unit, images):
    """The vehicle is connected in B and asks for nothing: a valid Nova upload is accepted, held (`$FS` is the next
    control frame, the state lists the gate `firmware_update` and says paused by the gate), a resume is answered 409
    `gate_closed` listing the gate, and the heap line says the hold was proven (held reserve). Spec "Vehicle
    connected but not charging", "Hold during a connected vehicle" (Q3)."""
    _ready(unit)
    start = len(_log(unit))
    result = run_upload(unit, _bad(unit, images), login_token(unit))
    held = hold_in_state(unit)
    assert held["status"]["kind"] in ("connected", "paused"), held["status"]
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=20, what="the controller asleep", step_s=0.25)
    wait_until(lambda: state_doc(unit)["status"]["kind"] == "paused", timeout_s=20, what="paused", step_s=0.25)
    doc = state_doc(unit)
    assert doc["status"]["paused_by"] == "gate" and "firmware_update" in doc["closed_gates"], doc
    status, _, body = post_json(unit, "/api/v1/commands/resume", {})
    assert status == 409 and body["error"]["code"] == "gate_closed" and "firmware_update" in body["error"]["gates"], \
        (status, body)
    text = _log(unit)[start:]
    frames = control_frames(text)
    print(f"6.2 control frames during the upload: {frames}")
    assert frames and frames[0][1] == "FS" and [b for _, b in frames].count("FS") == 1, frames
    assert not [f for f in frames if f[1] in ("FE", "SB")], frames
    # The upload reads the snapshot every 250 ms: its line can follow the state's `paused` by that much.
    proven = wait_log(unit, HOLD_PROVEN, start, timeout_s=30)
    assert proven.group(3) == "proven, held", proven.group(0)
    _wait_ended(result)
    assert (result["status"], result["code"]) == (422, "invalid_image"), result


# ---- 6.3 ---------------------------------------------------------------------------------------------------------

def test_scenario_vehicle_plugged_in_during_an_upload(unit, images):
    """Simulator in A, a held upload, the vehicle plugged in (and asking for charge) at 50 %: the controller stays
    asleep (0xFE) from the pause on and never reports 0x03 during the upload, no `$FE` or `$SB` is sent while the hold
    is in force, and the update runs to its end (422 `sha256`). Simulator gap (A20): the vehicle flag 0x0100 is not
    asserted, the state only."""
    _ready(unit, plugged=False)
    start = len(_log(unit))
    relay_start = len(relay_text(unit))
    result = run_upload(unit, _bad(unit, images), login_token(unit))
    hold_in_state(unit)
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=20, what="the controller asleep", step_s=0.25)
    samples: list[int] = []
    stop = threading.Event()

    def sample() -> None:
        while not stop.is_set():
            samples.append(sim_state(unit))
            stop.wait(0.5)

    t = threading.Thread(target=sample, daemon=True)
    t.start()
    try:
        wait_until(lambda: (state_doc(unit).get("firmware_update") or {}).get("received_bytes", 0) >= 600_000,
                   timeout_s=120, what="50 % of the body", step_s=0.5)
        sim_post(unit, "/api/ev/connect")
        sim_post(unit, "/api/ev/request_charge")
        time.sleep(4)
        assert state_doc(unit)["status"]["kind"] == "paused"
        _wait_ended(result)
        ended = _released(unit, start)
    finally:
        stop.set()
        t.join(timeout=5)
    text = _log(unit)[start:]
    print(f"6.3 simulator states during the held upload: {sorted(set(samples))} ({len(samples)} samples)")
    assert set(samples) == {ASLEEP}, sorted(set(samples))
    assert (result["status"], result["code"]) == (422, "invalid_image"), result
    held_frames = [(ms, b) for ms, b in control_frames(text) if ms < ended]
    assert [b for _, b in held_frames] == ["FS"], held_frames
    relay = relay_text(unit, relay_start)
    assert not forbidden_frames(text) and not forbidden_frames(relay), (forbidden_frames(text), forbidden_frames(relay))
    # After the release the vehicle that has been waiting charges: `$FE` at least the dwell later (task 6.4 reads it).
    fe = _first_fe_after(unit, start, ended)
    assert fe - ended >= DWELL_MS - STAMP_LAG_MS, (fe, ended)
    wait_charging(unit, timeout_s=120)
    park_vehicle(unit)


def test_scenario_console_resume_during_an_update_hold(unit, images):
    """With the console option on (an installer session), a console `$FE` during a held upload is answered 409
    `command_refused` reason `firmware_update`, so is `$FD` and `$FR`; the console log and the relay log show no
    console `$FE`; a read (`$GS`) is still served. Design D2 "Debug console", I1."""
    _ready(unit)
    start = len(_log(unit))
    token = login_token(unit)
    auth = {"Authorization": f"Bearer {token}"}
    status, _, doc = http_request(unit.port, "PUT", "/api/v1/installer/console",
                                  headers={"Content-Type": "application/json", **auth}, body=b'{"rapi_console":true}',
                                  timeout=20)
    assert status == 200 and doc == {"rapi_console": True}, (status, doc)
    result = run_upload(unit, _bad(unit, images), token)
    hold_in_state(unit)
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=20, what="the controller asleep", step_s=0.25)
    answers = {}
    for command in ("$FE", "$FD", "$FR"):
        status, _, body = post_json(unit, "/api/v1/installer/console/rapi", {"command": command}, headers=auth)
        answers[command] = (status, body["error"].get("code"), body["error"].get("reason"))
    print(f"6.3 console during the hold: {answers}")
    assert all(a == (409, "command_refused", "firmware_update") for a in answers.values()), answers
    status, _, body = post_json(unit, "/api/v1/installer/console/rapi", {"command": "$GS"}, headers=auth)
    assert status == 200 and body["outcome"] == "ok", (status, body)
    assert sim_state(unit) == ASLEEP
    _wait_ended(result)
    ended = _released(unit, start)
    text = _log(unit)[start:]
    assert not [f for f in control_frames(text) if f[0] < ended and f[1] != "FS"], control_frames(text)
    assert "console: #" in text and not re.search(r"console: #\d+ sent seq \S+\s*\n[^\n]*TX \$(FE|FD|FR)", text), text[-800:]
    assert not [b for _, b in tx_stamps(text) if b in ("FD", "FR")], "a console `$FD` or `$FR` reached the controller"
    http_request(unit.port, "PUT", "/api/v1/installer/console", headers={"Content-Type": "application/json", **auth},
                 body=b'{"rapi_console":false}', timeout=20)
    _first_fe_after(unit, start, ended)  # Nova's own, after the dwell: the unit is left awake for the next tests
    _ready(unit)


# ---- 6.4: release paths ------------------------------------------------------------------------------------------

def _check_release(emu: ChainEmu, start: int, label: str) -> tuple[int, int]:
    """The gate reopened and is gone from the state; Nova's first `$FE` comes at least the dwell after the reopen and
    at least the minimum off time after the hold's `$FS` (spec "Client gone during the body", design I5); exactly one
    `$FE`; the controller is awake again. Returns (reopen ms, `$FE` ms), guest times."""
    ended = _released(emu, start)
    fs = [ms for ms, body in control_frames(_log(emu)[start:]) if body == "FS"]
    assert fs, "no `$FS` for the hold"
    fe = _first_fe_after(emu, start, ended)
    frames = control_frames(_log(emu)[start:])
    print(f"6.4 {label}: gate reopened at {ended} ms, `$FE` at {fe} ms ({fe - ended} ms after the reopen, "
          f"{fe - fs[0]} ms after the `$FS`); frames {frames}")
    assert fe - ended >= DWELL_MS - STAMP_LAG_MS and fe - fs[0] >= DWELL_MS, (ended, fe, fs)
    assert [b for _, b in frames].count("FE") == 1 and not [b for _, b in frames if b == "SB"], frames
    wait_until(lambda: sim_state(emu) in (1, 2, 3), timeout_s=20, what="the controller awake", step_s=0.5)
    return ended, fe


def _held(emu: ChainEmu, images: dict, plugged: bool = True) -> tuple[int, bytes, dict]:
    _ready(emu, plugged)
    return len(_log(emu)), otadata_now(emu), _erases(emu)


def test_scenario_client_gone_at_300000_bytes(unit, images):
    """The client closes the connection after 300,000 B of a held upload: the latch and the hold are released together
    (the state no longer lists the gate, `otadata` unchanged, no restart), and `$FE` comes after the dwell. Spec "Client
    gone during the body", I3, I5."""
    start, otadata, erases = _held(unit, images)
    count = banners(unit)
    data = _other(unit, images).read_bytes()
    s = _raw_upload(unit, login_token(unit), len(data))
    s.sendall(data[:300_000])
    hold_in_state(unit)
    wait_until(lambda: (state_doc(unit).get("firmware_update") or {}).get("received_bytes", 0) >= 290_000, timeout_s=60,
               what="300,000 B received", step_s=0.25)
    s.close()
    _check_release(unit, start, "client gone at 300000 B")
    assert otadata_now(unit) == otadata and banners(unit) == count
    assert state_doc(unit).get("firmware_update") is None


def test_scenario_corrupted_byte_releases_the_hold(unit, images):
    """A byte flipped inside a segment: 422 `invalid_image` at the end of the body, the hold released and the first
    `$FE` after the dwell."""
    start, otadata, _ = _held(unit, images)
    from test_ota import _segments
    data = bytearray(_other(unit, images).read_bytes())
    segment = _segments(bytes(data))[0]
    data[segment[0] + 8 + segment[2] // 2] ^= 0x01
    path = WORKDIR / "corrupted.bin"
    path.write_bytes(bytes(data))
    result = run_upload(unit, path, login_token(unit))
    hold_in_state(unit)
    _wait_ended(result)
    assert (result["status"], result["code"]) == (422, "invalid_image") and \
        result["doc"]["error"]["reason"] in ("checksum", "sha256"), result
    _check_release(unit, start, "422 corrupted byte")
    assert otadata_now(unit) == otadata


def test_scenario_stalled_upload_releases_the_hold(unit, images):
    """100,000 B then nothing: 400 `invalid_body` after the 10 s idle bound, the hold released, `$FE` after the dwell."""
    start, otadata, _ = _held(unit, images)
    data = _other(unit, images).read_bytes()
    s = _raw_upload(unit, login_token(unit), len(data))
    s.sendall(data[:100_000])
    hold_in_state(unit)
    answer, first, closed = _read_answer(s, 40)
    s.close()
    assert answer.startswith(b"HTTP/1.1 400") and b'"invalid_body"' in answer, answer[:200]
    _check_release(unit, start, "stall 10 s")
    assert otadata_now(unit) == otadata


def test_scenario_storage_error_releases_the_hold(unit, images):
    """A flipped byte of a sector buffer before its read-back (`/debug/ota-flip`): 503 `storage_error`, the hold released
    in the same step as the latch, `$FE` after the dwell."""
    start, otadata, _ = _held(unit, images)
    assert post_json(unit, "/debug/ota-flip", {"armed": 1})[0] == 200
    result = run_upload(unit, _other(unit, images), login_token(unit))
    hold_in_state(unit)
    _wait_ended(result)
    assert (result["status"], result["code"]) == (503, "storage_error"), result
    _check_release(unit, start, "storage_error")
    assert otadata_now(unit) == otadata


def test_scenario_user_pause_made_during_the_upload_is_kept(unit, images):
    """The user pauses during a held upload that then fails (422): after the release no `$FE` is sent while 60 s of guest
    time pass, the status stays "paused by the user", and a resume then works. Spec "User pause kept after a failed
    upload"."""
    start, otadata, _ = _held(unit, images)
    result = run_upload(unit, _bad(unit, images), login_token(unit))
    hold_in_state(unit)
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=20, what="the controller asleep", step_s=0.25)
    assert post_json(unit, "/api/v1/commands/pause", {})[0] == 200
    wait_until(lambda: state_doc(unit)["status"]["kind"] == "paused", timeout_s=10, what="paused", step_s=0.25)
    _wait_ended(result)
    ended = _released(unit, start)
    wait_until(lambda: uptime_ms(unit) >= ended + 60_000, timeout_s=120, what="60 s of guest time", step_s=1.0)
    text = _log(unit)[start:]
    print(f"6.4 user pause kept: control frames {control_frames(text)}")
    assert [b for _, b in control_frames(text)] == ["FS"], control_frames(text)
    doc = state_doc(unit)
    assert doc["status"]["kind"] == "paused" and doc["status"]["paused_by"] == "user_pause", doc["status"]
    assert sim_state(unit) == ASLEEP
    status, _, body = post_json(unit, "/api/v1/commands/resume", {})
    assert status == 200, (status, body)
    wait_until(lambda: sim_state(unit) in (1, 2, 3), timeout_s=60, what="the controller awake", step_s=0.5)
    assert otadata_now(unit) == otadata


# ---- 6.5: comms loss through the relay cut --------------------------------------------------------------------------

def _cut(emu: ChainEmu, seconds: int) -> None:
    assert _control(emu.unit["relay_ctl"], f"cut {seconds}") == "ok"


def _link(emu: ChainEmu) -> str:
    return state_doc(emu)["link"]


def test_scenario_hold_not_proven_with_the_link_down(unit, images):
    """The relay is cut and the link is down when a held upload raises its hold (design D7, spec "Link down at
    admission", "Hold not proven with the link down"): the upload is accepted and goes on after the proof wait with the
    hold not proven (the log says "full heap reserve"), the state lists the gate, the controller stays awake while the
    link is down, and `$FS` goes out right after the resync (the hold acts once the link is up again)."""
    _ready(unit)
    start = len(_log(unit))
    _cut(unit, 600)
    wait_until(lambda: _link(unit) == "down", timeout_s=60, what="the link down", step_s=0.5)
    result = run_upload(unit, _bad(unit, images), login_token(unit))
    hold_in_state(unit)
    proven = wait_log(unit, HOLD_PROVEN, start, timeout_s=30)
    assert proven.group(3) == "not proven, full", proven.group(0)
    assert sim_state(unit) == 2, "the controller was paused while the link was cut"
    assert not control_frames(_log(unit)[start:]), control_frames(_log(unit)[start:])
    assert (state_doc(unit).get("firmware_update") or {}).get("total_bytes"), "the upload did not start"
    _cut(unit, 0)
    wait_until(lambda: _link(unit) == "up", timeout_s=120, what="the link back", step_s=0.5)
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=30, what="the controller asleep", step_s=0.25)
    up = LINK_UP.findall(_log(unit)[start:])
    fs = [ms for ms, b in control_frames(_log(unit)[start:]) if b == "FS"]
    # The console line of the link event is stamped just after the turn that sends `$FS` (STAMP_LAG_MS).
    assert fs and int(up[-1]) <= fs[0] + STAMP_LAG_MS, (up, fs)
    _wait_ended(result)
    assert (result["status"], result["code"]) == (422, "invalid_image"), result
    _check_release(unit, start, "link down at admission")


def test_scenario_link_cut_while_held(unit, images):
    """The link is cut for 15 s in the middle of a held upload: the controller stays asleep (0xFE, no wake), no `$FE` is
    sent, the upload completes (422 `sha256`), and Nova's `$FE` comes after the resync and the dwell."""
    _ready(unit)
    start = len(_log(unit))
    result = run_upload(unit, _bad(unit, images), login_token(unit))
    hold_in_state(unit)
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=20, what="the controller asleep", step_s=0.25)
    wait_until(lambda: (state_doc(unit).get("firmware_update") or {}).get("received_bytes", 0) >= 300_000, timeout_s=60,
               what="a third of the body", step_s=0.5)
    _cut(unit, 15)
    wait_until(lambda: _link(unit) == "down", timeout_s=30, what="the link down", step_s=0.5)
    states = []
    for _ in range(12):
        states.append(sim_state(unit))
        time.sleep(0.5)
    assert set(states) == {ASLEEP}, states
    wait_until(lambda: _link(unit) == "up", timeout_s=60, what="the link back", step_s=0.5)
    _wait_ended(result)
    assert (result["status"], result["code"]) == (422, "invalid_image"), result
    assert [b for _, b in control_frames(_log(unit)[start:]) if b in ("FE", "SB")] == []
    _check_release(unit, start, "cut while held")


def test_scenario_link_cut_at_release(unit, images):
    """The link is cut right after a held upload failed: the gate reopened, but Nova's `$FE` comes only after the resync
    (and at least the dwell after the reopen)."""
    _ready(unit)
    start = len(_log(unit))
    result = run_upload(unit, _bad(unit, images), login_token(unit))
    hold_in_state(unit)
    _wait_ended(result)
    _cut(unit, 45)
    ended = _released(unit, start)
    wait_until(lambda: _link(unit) == "down", timeout_s=30, what="the link down", step_s=0.5)
    fe = _first_fe_after(unit, start, ended, timeout_s=200)
    up = [int(m.group(1)) for m in LINK_UP.finditer(_log(unit)[start:]) if int(m.group(1)) > ended]
    print(f"6.5 cut at release: reopen {ended} ms, link up at {up}, `$FE` at {fe} ms")
    assert up and fe >= up[0], (up, fe)
    assert fe - ended >= DWELL_MS - STAMP_LAG_MS
    wait_until(lambda: sim_state(unit) in (1, 2, 3), timeout_s=30, what="the controller awake", step_s=0.5)


def test_scenario_hold_proven_in_state_a(unit, images):
    """No vehicle (state A) on a live link: the hold is proven within 3000 ms of its `$FS` (the log's "hold proven, held
    heap reserve"), `closed_gates` lists the gate."""
    _ready(unit, plugged=False)
    start = len(_log(unit))
    result = run_upload(unit, _bad(unit, images), login_token(unit))
    hold_in_state(unit)
    proven = wait_log(unit, HOLD_PROVEN, start, timeout_s=30)
    fs = [ms for ms, b in control_frames(_log(unit)[start:]) if b == "FS"]
    print(f"6.5 hold proven in A: `$FS` at {fs}, proven line at {proven.group(1)} ms")
    assert proven.group(3) == "proven, held" and fs and int(proven.group(1)) - fs[0] <= 3000, (proven.group(0), fs)
    assert sim_state(unit) == ASLEEP
    _wait_ended(result)
    assert (result["status"], result["code"]) == (422, "invalid_image"), result
    _check_release(unit, start, "state A")


def test_scenario_hold_proven_with_the_controller_already_paused_by_nova(unit, images):
    """Mode Off (the controller sleeps after Nova's accepted `$FS`): a held upload's hold is proven within 3000 ms (every
    reading refreshes the confirmation, design A29), and no second `$FS` is needed."""
    _ready(unit)
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "off"})[0] == 200
    wait_until(lambda: sim_state(unit) == ASLEEP and state_doc(unit)["mode"] == "off", timeout_s=30, what="Off",
               step_s=0.5)
    wait_until(lambda: "config: UserStored" in _log(unit)[-4000:], timeout_s=30, what="the Off stored", step_s=0.5)
    start = len(_log(unit))
    result = run_upload(unit, _bad(unit, images), login_token(unit))
    hold_in_state(unit)
    proven = wait_log(unit, HOLD_PROVEN, start, timeout_s=30)
    print(f"6.5 hold proven while paused by Nova: {proven.group(0)}")
    assert proven.group(3) == "proven, held", proven.group(0)
    _wait_ended(result)
    assert (result["status"], result["code"]) == (422, "invalid_image"), result
    assert not [b for _, b in control_frames(_log(unit)[start:]) if b == "FE"], "an `$FE` in mode Off"
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
    wait_until(lambda: sim_state(unit) in (1, 2, 3), timeout_s=120, what="the controller awake", step_s=1.0)


def test_scenario_held_upload_keeps_its_reserve_at_its_first_sector(unit, images):
    """3 streams, nothing else in flight, the hold proven, and heap taken on purpose (`/debug/heap-leave`): the free
    heap sits between the held need and the full need, so the upload passes `Block::take` with the held reserve and must
    pass `ota::start` with the same one: it writes its first sector and runs to its end (422 `sha256`), never 503 `busy`
    (design D7, I11)."""
    from test_stream_heap import FULL_NEED, HELD_NEED, _connect, _stats
    from ota_chain import STATION_HOST
    _ready(unit, plugged=False)
    streams = [_connect(unit.port, STATION_HOST) for _ in range(3)]
    try:
        token = login_token(unit)  # before the settle: a login just closed still holds its request buffer at the admission
        time.sleep(7)
        post_json(unit, "/debug/heap-leave", {"bytes": FULL_NEED - 4096})
        heap = _stats(unit.port, STATION_HOST)["heap"]
        print(f"6.5 3 streams, held upload: free {heap['free']} B, min_free {heap['min_free']} B")
        assert HELD_NEED <= heap["free"] < FULL_NEED, f"free heap {heap['free']} B is not between the two figures"
        start = len(_log(unit))
        result = run_upload(unit, _bad(unit, images), token)
        hold_in_state(unit)
        proven = wait_log(unit, HOLD_PROVEN, start, timeout_s=30)
        assert proven.group(3) == "proven, held", proven.group(0)
        wait_log(unit, UPLOAD_STARTED, start, timeout_s=30)
        _wait_ended(result)
        assert (result["status"], result["code"]) == (422, "invalid_image"), result
        low = _stats(unit.port, STATION_HOST)["heap"]["min_free"]
        print(f"6.5 min_free after the upload {low} B")
        assert low >= 32_768, low
    finally:
        post_json(unit, "/debug/heap-leave", {"bytes": 0})
        for s in streams:
            s.close()
    _check_release(unit, start, "3 streams")


# ---- 6.12: crash ---------------------------------------------------------------------------------------------------

def test_scenario_crash_during_an_upload(unit, images):
    """State A, a held upload at about 50 %, the controller asleep and the note set, then `POST /debug/panic`: the next
    boot finds the running entry's note (nothing switched), logs `boot: hand-over note valid`, reports a pause of Nova's
    at every read, sends one `$FE` 30 s after its start at the earliest, and `otadata` is unchanged (spec "Crash during an
    upload"; m2-pause-across-restart D1, D5)."""
    start, otadata, _ = _held(unit, images, plugged=False)
    count = banners(unit)
    data = _other(unit, images).read_bytes()
    s = _raw_upload(unit, login_token(unit), len(data))
    s.sendall(data[:len(data) // 2])
    hold_in_state(unit)
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=20, what="the controller asleep", step_s=0.25)
    wait_until(lambda: (state_doc(unit).get("firmware_update") or {}).get("received_bytes", 0) >= len(data) // 2 - 8192,
               timeout_s=60, what="50 % of the body", step_s=0.5)
    entry = wait_until(lambda: (n := last_note(_log(unit)[start:])) not in (None, "clear") and n, timeout_s=20,
                       what="the note set")
    mark = len(_log(unit))
    try:
        post_json(unit, "/debug/panic", {})
    except OSError:
        pass  # the panic resets the chip before the answer
    s.close()
    wait_until(lambda: banners(unit) > count, timeout_s=120, what="the reboot")

    def boot_text() -> str:
        return _log(unit)[_log(unit).rfind(test_ota.BANNER):]

    nova_pause_until(unit, lambda: any(b == "FE" for _, b in control_frames(boot_text())), "Nova's `$FE` after the crash")
    assert NOTE_WORDS.findall(_log(unit)[mark:]) == [entry], NOTE_WORDS.findall(_log(unit)[mark:])
    assert NOTE_BOOT.search(boot_text()).group(2) == "valid", NOTE_BOOT.search(boot_text()).group(0)
    frames = control_frames(boot_text())
    print(f"5.4 crash during an upload: note of entry {entry}, control frames of the next boot {frames}")
    assert [b for _, b in frames].count("FE") == 1 and {b for _, b in frames} <= {"FE", "SB"}, frames
    assert frames[0][0] >= DWELL_MS, frames
    wait_until(lambda: sim_state(unit) == 1, timeout_s=60, what="the controller awake", step_s=0.5)
    assert otadata_now(unit) == otadata


def test_scenario_relay_log_of_the_hold_tests_has_no_forbidden_frame(unit):
    """I10: in the relay log of every test above (and the console of the unit), none of `$SC n M`, `$FF <safety> 0`,
    `$Z0`, `$FF E`, `$FC`."""
    relay, console = relay_text(unit), _log(unit)
    sent = [b for _, b in tx_stamps(console)]
    print(f"relay log {len(relay)} B, {len(sent)} frames in the console, distinct commands: {sorted(set(b.split()[0] for b in sent))}")
    assert len(sent) > 100
    assert not forbidden_frames(relay) and not forbidden_frames(console), (forbidden_frames(relay), forbidden_frames(console))
