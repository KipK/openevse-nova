"""L2: the hand-over across an update's restart (change m2-ota-not-while-charging, tasks 6.6 and the installer-restart
and Off rows of 6.8, as adapted by m2-pause-across-restart 5.4: the note follows Nova's pause, not the update; design D2
to D6 of that change, I6, I7, I12, I13 of the first). esp-emu esp32s3 on the
chain of `test_reset.chain_unit`, one unit, tests in file order (updates alternate the `test` images A and B, the
older image `m` is this tree's image built with `--features no-handover-note`, so it behaves as an image from before this
change, built by `ci-run.sh nova build`).

Oracles. The boot line `boot: hand-over note <valid|none|stale>` says what the boot accepted, and `boot: hand-over
words <N|none>` (before the banner) what it found. While an image runs, the control loop logs every change of the note
(`control: hand-over note set (entry N)` or `clear`; `network: ...` for a clear by a command or a switch): the last one
before the restart is what the restart leaves. There is a note only once Nova's `$SB` has released the boot lock.
esp-emu keeps RTC slow memory across the guest's software resets and
across images (design A18, probe 0.1), so the note crosses the switch as on silicon. Simulator limits (A20, R5): a
plug-in while asleep raises no vehicle flag, the sleep survives `$FR`, and no button or timer wakes the controller:
none of these is asserted.

Figures recorded in `artifacts/ota-handover/figures.txt` (copied into design D4, A31 and the task notes): the time from
the last body byte to the restart request, and from the new image's boot to its first state observation.

L2 evidence only. Switched on by NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1. Logs in `artifacts/ota-handover/`.
"""
import os
import re
from pathlib import Path

import pytest

from ota_chain import (ARTIFACTS, HOLD_PROVEN, LINK_UP, NOTE_BOOT, NOTE_CHANGE, NOTE_WORDS, SWITCHING, VERIFIED,
                       ChainEmu, banners, older_image, build_suffix, chain_ota_unit, control_frames,
                       forbidden_frames, hold_in_state, is_nova_pause, last_note, login_token, ota_images, post_json, relay_text,
                       run_upload, sim_post, sim_state, state_doc, uptime_ms, wait_confirmed, wake_controller,
                       wait_lock_released, wait_status, _log)
from test_http import http_request, wait_until
from test_ota import BANNER, MARKED, RESTART_ASKED, SWITCHED, _auth
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]
WORKDIR = ARTIFACTS / "ota-handover"
ASLEEP = 254
HANDOVER_MAX_MS = 15_000  # design D5
FIRST_OBSERVATION_MAX_MS = HANDOVER_MAX_MS // 3  # design A31: must stay under a third of the bound
FIGURES = WORKDIR / "figures.txt"
# The first state observation of a boot: the first `Status(..)` event that is not the boot-time `Unknown`.
FIRST_STATUS = re.compile(r"^\s*(\d+) INFO +\S+: charger: event \d+ Status\((?!Unknown)", re.M)


@pytest.fixture(scope="module")
def images():
    return ota_images(WORKDIR)


@pytest.fixture(scope="module")
def older():
    """The older image M (app image, an update uploads it): `--features no-handover-note`, see `ota_chain.older_image`.
    Requested before `unit`, so a missing image stops the downgrade test alone, before any unit starts."""
    return older_image()


@pytest.fixture(scope="module")
def unit(images):
    with chain_ota_unit(images, WORKDIR / "unit") as emu:
        yield emu


def _note(line: str) -> None:
    print(line)
    FIGURES.parent.mkdir(parents=True, exist_ok=True)
    with FIGURES.open("a") as fh:
        fh.write(line + "\n")


def _other(emu: ChainEmu, images: dict) -> tuple[Path, str]:
    return (images["b"], "b") if build_suffix(emu) == "a" else (images["a"], "a")


def _ready(emu: ChainEmu, plugged: bool = True) -> None:
    """A confirmed image, no charge, the controller awake in B (vehicle connected, asking nothing) or in A."""
    wait_confirmed(emu)
    sim_post(emu, "/api/ev/connect" if plugged else "/api/ev/disconnect")
    sim_post(emu, "/api/ev/stop_charge")
    wake_controller(emu)
    wait_until(lambda: sim_state(emu) == (2 if plugged else 1), timeout_s=60, what="the vehicle's state", step_s=0.5)
    wait_status(emu, ("connected",) if plugged else ("disconnected",), "the state to follow", 60)
    wait_lock_released(emu)  # a boot-locked controller would give no note


def _boot_text(emu: ChainEmu) -> str:
    """The console from the line of the last boot's banner (its stamp is the guest's time since that boot)."""
    text = _log(emu)
    return text[text.rfind("\n", 0, text.rfind(BANNER)) + 1:]


def _wait_boot(emu: ChainEmu, count: int, suffix: str, timeout_s: float = 240) -> None:
    wait_until(lambda: banners(emu) > count, timeout_s=timeout_s, what="the restart")
    wait_until(lambda: build_suffix(emu) == suffix, timeout_s=timeout_s, what=f"image {suffix} on the API")


def _update(emu: ChainEmu, body: Path, suffix: str, during=None) -> dict:
    """One whole update through the route, `during()` called once the hold shows in the state. Returns the old image's
    console of the update, the figures of its end and the new image's boot (read by the callers)."""
    count, start = banners(emu), len(_log(emu))
    result = run_upload(emu, body, login_token(emu), retry_busy=True)
    hold_in_state(emu)
    if during:
        during()
    result["_thread"].join(timeout=400)
    assert result.get("status") == 202, result
    _wait_boot(emu, count, suffix)
    old = _log(emu)[start:]
    old = old[:old.find(BANNER)]
    return {"old": old, "start": start, "count": count, "result": result}


def _end_figures(label: str, old: str) -> dict:
    """Last sector verified -> switched -> restart requested, the old image's guest ms (design D4 budget, A16)."""
    verified, switched = VERIFIED.search(old), SWITCHED.search(old)
    asked = RESTART_ASKED.search(old, switched.end()) if switched else None
    assert verified and switched and asked, old[-800:]
    fig = {"verified": int(verified.group(1)), "switched": int(switched.group(1)), "asked": int(asked.group(1))}
    _note(f"6.4 {label}: last sector verified at {fig['verified']} ms, switched at {fig['switched']} ms, restart "
          f"requested at {fig['asked']} ms: {fig['asked'] - fig['verified']} ms from the last verified byte to the "
          f"restart request, {fig['asked'] - fig['switched']} ms after the switch")
    return fig


def _first_observation(label: str, boot: str) -> int:
    """Guest ms from the new image's boot (its banner is at about 0) to its first state observation."""
    seen = FIRST_STATUS.search(boot)
    up = LINK_UP.search(boot)
    assert seen and up, boot[:800]
    banner = int(re.match(r"^\s*(\d+)", boot).group(1)) if re.match(r"^\s*(\d+)", boot) else 0
    ms = int(seen.group(1)) - banner
    _note(f"6.6 {label}: boot at {banner} ms, link up at {up.group(1)} ms, first state observation at {seen.group(1)} ms "
          f"({ms} ms after the boot; `HANDOVER_MAX_MS` {HANDOVER_MAX_MS} ms)")
    assert ms < FIRST_OBSERVATION_MAX_MS, f"first observation {ms} ms after the boot, not under a third of the bound"
    return ms


def _one_resume(frames: list) -> None:
    """Nova's one resume: a single `$FE`, preceded by a `$SB` when the controller reports its boot lock (design A3), both
    at least the 30000 ms dwell after the boot."""
    assert [b for _, b in frames].count("FE") == 1 and {b for _, b in frames} <= {"FE", "SB"}, frames
    assert frames[0][0] >= 30_000, frames


def _held_asleep(boot: str) -> None:
    """A user pause held on a controller that already sleeps: one `$FS` at most, no `$FE`."""
    frames = control_frames(boot)
    assert [b for _, b in frames] in ([], ["FS"]), frames


def _no_run_frames(boot: str, until_ms: int) -> None:
    late = [(ms, b) for ms, b in control_frames(boot) if ms <= until_ms]
    assert not late, f"a run-state frame in the first {until_ms} ms: {late}"


def _wait_boot_ms(emu: ChainEmu, ms: int) -> None:
    wait_until(lambda: uptime_ms(emu) >= ms, timeout_s=300, what=f"{ms} ms of guest time after the boot", step_s=1.0)


# ---- tests --------------------------------------------------------------------------------------------------------

def test_scenario_update_with_the_controller_held_by_the_update_only(unit, images):
    """The vehicle waits in B, then asks for charge during the upload; the held update completes and the unit restarts: the
    old image's control loop leaves a note (its sequence is the switch's), the new image finds it and logs `boot: hand-over note valid`, reports
    "paused by Nova" (not a user pause), sends no `$FE` before 30000 ms of its start, then exactly one `$FE`, and the vehicle
    charges. Spec "Update with the controller held by the update only"."""
    _ready(unit)
    body, suffix = _other(unit, images)
    u = _update(unit, body, suffix, during=lambda: sim_post(unit, "/api/ev/request_charge"))
    old = u["old"]
    seq = SWITCHING.search(old)
    assert seq and last_note(old) == seq.group(3), (seq, NOTE_CHANGE.findall(old))
    # The old image's last lines, and the new one's words before its banner.
    assert NOTE_WORDS.findall(_log(unit)[u["start"]:]) == [seq.group(3)], NOTE_WORDS.findall(_log(unit)[u["start"]:])
    proven = HOLD_PROVEN.search(old)
    assert proven and proven.group(3) == "proven, held", proven
    _end_figures("held update", old)
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=60, what="the boot's note line", step_s=0.5)
    boot = _boot_text(unit)
    assert NOTE_BOOT.search(boot).group(2) == "valid", NOTE_BOOT.search(boot).group(0)
    _first_observation("held update", boot)
    wait_until(lambda: state_doc(unit)["status"]["kind"] != "unknown", timeout_s=60, what="the first status",
               step_s=0.25)
    doc = state_doc(unit)
    assert is_nova_pause(doc["status"]) and doc["status"]["paused_by"] != "resuming", doc["status"]
    assert sim_state(unit) == ASLEEP
    wait_until(lambda: uptime_ms(unit) >= 20_000, timeout_s=120, what="20 s of guest time", step_s=1.0)
    _no_run_frames(_boot_text(unit), 20_000)
    wait_until(lambda: sim_state(unit) == 3, timeout_s=120, what="the vehicle charging", step_s=1.0)
    frames = control_frames(_boot_text(unit))
    print(f"6.6 held update: control frames of the new image {frames}")
    _one_resume(frames)
    wait_status(unit, ("charging",), "charging", 60)


def test_scenario_note_used_by_one_boot_only(unit, images):
    """A hand-over that was used, then the new image restarts (an installer restart after the new image's resume, before any new
    switch, after the image's mark and the user's pause): the second boot logs `boot: hand-over note none` and holds the sleeping controller as a user pause,
    since a note is read and cleared by every boot."""
    _ready(unit)
    body, suffix = _other(unit, images)
    _update(unit, body, suffix)
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=60, what="the boot's note line", step_s=0.5)
    assert NOTE_BOOT.search(_boot_text(unit)).group(2) == "valid"
    # The restart comes after the image's mark: a restart before it would roll the unit back (spec "Rollback").
    wait_until(lambda: MARKED.search(_boot_text(unit)), timeout_s=120, what="the image mark", step_s=1.0)
    # The new image has resumed (one `$FE`, 30 s after its start): the user pauses, the controller sleeps again, so that a
    # second boot has a sleeping controller to report and only the note could say otherwise.
    wait_until(lambda: sim_state(unit) != ASLEEP, timeout_s=120, what="the resume", step_s=1.0)
    assert post_json(unit, "/api/v1/commands/pause", {})[0] == 200
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=60, what="the controller asleep", step_s=0.5)
    count, start = banners(unit), len(_log(unit))
    status, _, doc = http_request(unit.port, "POST", "/api/v1/installer/restart",
                                  headers={"Content-Type": "application/json", **_auth(unit)}, body=b"{}", timeout=60)
    assert status == 202, (status, doc)
    wait_until(lambda: banners(unit) > count, timeout_s=120, what="the second restart")
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=60, what="the second boot's note line", step_s=0.5)
    assert NOTE_BOOT.search(_boot_text(unit)).group(2) == "none", NOTE_BOOT.search(_boot_text(unit)).group(0)
    assert NOTE_WORDS.findall(_log(unit)[start:]) == ["none"], NOTE_WORDS.findall(_log(unit)[start:])
    wait_status(unit, ("paused",), "the sleeping controller reported", 120)
    assert state_doc(unit)["status"]["paused_by"] == "user_pause"
    wait_confirmed(unit)
    _held_asleep(_boot_text(unit))


def test_scenario_update_with_no_vehicle(unit, images):
    """Simulator in A, a held update completes: the new image wakes the controller with one `$FE` after the minimum off time
    and the dwell, and the controller reports state 0x01 afterwards. Spec "Update with no vehicle"."""
    _ready(unit, plugged=False)
    body, suffix = _other(unit, images)
    u = _update(unit, body, suffix)
    _end_figures("update with no vehicle", u["old"])
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=60, what="the boot's note line", step_s=0.5)
    assert NOTE_BOOT.search(_boot_text(unit)).group(2) == "valid"
    _first_observation("update with no vehicle", _boot_text(unit))
    assert sim_state(unit) == ASLEEP
    wait_until(lambda: sim_state(unit) == 1, timeout_s=120, what="state A after the `$FE`", step_s=1.0)
    frames = control_frames(_boot_text(unit))
    _one_resume(frames)
    wait_status(unit, ("disconnected",), "no vehicle", 60)


def test_scenario_user_paused_during_the_upload(unit, images):
    """The user pauses during a held upload that then completes: the note is left clear, the new image logs `boot: hand-over note none`, reports a user pause and sends no `$FE` for 60 s of
    its life."""
    _ready(unit)
    body, suffix = _other(unit, images)
    start = len(_log(unit))

    def pause():
        # The note, not the simulator's sleep: Nova reads that sleep up to about 500 ms later, and a pause accepted in
        # between leaves no note to clear (nightly 51276919685).
        wait_until(lambda: last_note(_log(unit)[start:]) not in (None, "clear"), timeout_s=20, what="the note set",
                   step_s=0.25)
        assert post_json(unit, "/api/v1/commands/pause", {})[0] == 200
        wait_until(lambda: state_doc(unit)["status"].get("paused_by") == "user_pause", timeout_s=10, what="user pause",
                   step_s=0.25)

    u = _update(unit, body, suffix, during=pause)
    # The hold had set the note; the pause cleared it and the switch did not bring it back.
    changes = [m[2] or "clear" for m in NOTE_CHANGE.findall(u["old"])]
    assert changes and changes[-1] == "clear", changes
    print(f"6.6 user pause: note changes {changes}")
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=60, what="the boot's note line", step_s=0.5)
    assert NOTE_BOOT.search(_boot_text(unit)).group(2) == "none"
    wait_status(unit, ("paused",), "the sleeping controller reported", 120)
    assert state_doc(unit)["status"]["paused_by"] == "user_pause"
    _wait_boot_ms(unit, 60_000)
    _held_asleep(_boot_text(unit))
    assert sim_state(unit) == ASLEEP


def test_scenario_link_down_at_the_restart(unit, images):
    """The link is cut in the middle of a held upload (the hold proven first) and stays cut through the restart: the control
    loop clears the note when the link goes down and does not set it again, the new image logs `none`, and the
    sleeping controller is held as a user pause: no `$FE` within 45 s of the link's return."""
    _ready(unit)
    body, suffix = _other(unit, images)

    def cut():
        wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=20, what="the controller asleep", step_s=0.25)
        wait_until(lambda: (state_doc(unit).get("firmware_update") or {}).get("received_bytes", 0) >= 500_000,
                   timeout_s=60, what="a part of the body", step_s=0.5)
        assert _control(unit.unit["relay_ctl"], "cut 600") == "ok"
        wait_until(lambda: state_doc(unit)["link"] == "down", timeout_s=30, what="the link down", step_s=0.5)

    u = _update(unit, body, suffix, during=cut)
    changes = [m[2] or "clear" for m in NOTE_CHANGE.findall(u["old"])]
    assert changes and changes[-1] == "clear", changes
    print(f"6.6 link down at the restart: note changes {changes}")
    assert _control(unit.unit["relay_ctl"], "cut 0") == "ok"
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=60, what="the boot's note line", step_s=0.5)
    assert NOTE_BOOT.search(_boot_text(unit)).group(2) == "none"
    wait_status(unit, ("paused",), "the sleeping controller reported", 120)
    assert state_doc(unit)["status"]["paused_by"] == "user_pause"
    up = int(LINK_UP.search(_boot_text(unit)).group(1))
    wait_until(lambda: uptime_ms(unit) >= up + 45_000, timeout_s=120, what="45 s after the link", step_s=1.0)
    _held_asleep(_boot_text(unit))


def test_scenario_hand_over_hint_expires(unit, images):
    """The relay is cut from the control loop's note for the new entry until 22 s after it, so that the new image boots with a valid note but
    its first state observation comes after `HANDOVER_MAX_MS` (15 s from its charger's creation): the hint is discarded,
    the sleeping controller is held as a user pause, no `$FE` follows."""
    _ready(unit)
    body, suffix = _other(unit, images)
    count, start = banners(unit), len(_log(unit))
    result = run_upload(unit, body, login_token(unit), retry_busy=True)
    hold_in_state(unit)
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=20, what="the controller asleep", step_s=0.25)
    # The cut starts as soon as the control loop names the new entry: the reset follows the switch before the link can
    # read as down, which would clear the note.
    def named() -> str | None:
        text = _log(unit)[start:]
        seq = SWITCHING.search(text)
        return seq.group(3) if seq and last_note(text) == seq.group(3) else None

    seq = wait_until(named, timeout_s=300, what="the note for the new entry", step_s=0.02)
    assert _control(unit.unit["relay_ctl"], "cut 22") == "ok"
    result["_thread"].join(timeout=60)
    wait_until(lambda: banners(unit) > count, timeout_s=120, what="the restart")
    wait_until(lambda: build_suffix(unit) == suffix, timeout_s=240, what=f"image {suffix} on the API")
    assert NOTE_WORDS.findall(_log(unit)[start:]) == [seq], NOTE_WORDS.findall(_log(unit)[start:])
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=60, what="the boot's note line", step_s=0.5)
    assert NOTE_BOOT.search(_boot_text(unit)).group(2) == "valid"
    wait_until(lambda: state_doc(unit)["link"] == "up", timeout_s=120, what="the link back", step_s=0.5)
    boot = _boot_text(unit)
    up = int(LINK_UP.search(boot).group(1))
    banner = int(re.match(r"^\s*(\d+)", boot).group(1))
    print(f"6.6 hint expiry: link back at {up} ms after a boot at {banner} ms")
    assert up - banner > HANDOVER_MAX_MS, f"the link came back {up - banner} ms after the boot: the cut was too short"
    wait_status(unit, ("paused",), "the sleeping controller reported", 60)
    assert state_doc(unit)["status"]["paused_by"] == "user_pause"
    wait_until(lambda: uptime_ms(unit) >= up + 45_000, timeout_s=120, what="45 s after the link", step_s=1.0)
    _held_asleep(_boot_text(unit))


def test_scenario_installer_restart_after_the_switch(unit, images):
    """An installer restart requested just after the switch of a held update, before the switch's own restart (spec
    "Installer restart after the switch", I12): the restart waits as an unattended restart (the log line "update switched,
    waiting up to 60 s for pending writes"), and the restart leaves the control loop's note: its last change names the
    switch's `otadata` sequence, and the new image logs `boot: hand-over note valid`."""
    _ready(unit)
    body, suffix = _other(unit, images)
    count, start = banners(unit), len(_log(unit))
    result = run_upload(unit, body, login_token(unit), retry_busy=True)
    hold_in_state(unit)
    wait_until(lambda: SWITCHING.search(_log(unit)[start:]), timeout_s=300, what="the switch", step_s=0.02)
    status, _, doc = http_request(unit.port, "POST", "/api/v1/installer/restart",
                                  headers={"Content-Type": "application/json", **_auth(unit)}, body=b"{}", timeout=60)
    result["_thread"].join(timeout=60)
    print(f"6.8 installer restart after the switch: status {status}; upload {result.get('status')}")
    assert status in (202, 409, 503), (status, doc)
    _wait_boot(unit, count, suffix)
    old = _log(unit)[start:]
    old = old[:old.find(BANNER)]
    assert "restart: update switched, waiting up to 60 s for pending writes" in old, old[-1200:]
    seq = SWITCHING.search(old)
    assert seq and last_note(old) == seq.group(3), (seq, NOTE_CHANGE.findall(old))
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=60, what="the boot's note line", step_s=0.5)
    assert NOTE_BOOT.search(_boot_text(unit)).group(2) == "valid"


def test_scenario_stale_note_after_a_downgrade(older, unit, images):
    """Design I13 (esp-emu keeps the words across images, A18). This change's image X, held, uploads the older image M
    (`--features no-handover-note`: it behaves as an image from before this change): X leaves a note naming the switch's
    sequence, M boots and neither reads nor clears it (no `boot: hand-over` line in M's boot) and never writes one.
    The user then pauses through M's API (resume, then pause: a user pause); M uploads the other image of this change, with
    no emulator power cycle. That image logs `boot: hand-over note stale`, reports `paused_by: user_pause` and sends no
    `$FE` within 60 s of its life."""
    _ready(unit)
    count, start = banners(unit), len(_log(unit))
    result = run_upload(unit, older, login_token(unit), retry_busy=True)
    hold_in_state(unit)
    result["_thread"].join(timeout=400)
    assert result.get("status") == 202, result
    _wait_boot(unit, count, "m")
    first = _log(unit)[start:]
    first = first[:first.find(BANNER)]
    seq = SWITCHING.search(first).group(3)
    assert last_note(first) == seq, NOTE_CHANGE.findall(first)
    print(f"6.6 downgrade: X left the note for entry {seq}")
    # M neither reads nor clears the note, and it holds the sleeping controller as a user pause. Wait for its own mark
    # (30 s), then the user resumes (the controller wakes) and pauses again: a user pause, which M loses at its restart.
    wait_until(lambda: MARKED.search(_boot_text(unit)), timeout_s=120, what="the older image's mark")
    m_boot = _log(unit)[start:]
    assert not NOTE_BOOT.search(_boot_text(unit)) and not NOTE_WORDS.search(m_boot), "the older image read the note"
    wake_controller(unit)
    wait_until(lambda: sim_state(unit) == 2, timeout_s=60, what="the controller awake in B", step_s=0.5)
    wait_until(lambda: post_json(unit, "/api/v1/commands/pause", {})[0] == 200, timeout_s=60, what="the pause", step_s=2)
    wait_until(lambda: sim_state(unit) == ASLEEP, timeout_s=30, what="the controller asleep", step_s=0.5)
    count, start = banners(unit), len(_log(unit))
    # Either image of this change will do: the note names the first switch's sequence, not an image.
    result = run_upload(unit, images["b"], login_token(unit), retry_busy=True)
    result["_thread"].join(timeout=400)
    assert result.get("status") == 202, result
    wait_until(lambda: banners(unit) > count, timeout_s=240, what="the restart")
    wait_until(lambda: NOTE_BOOT.search(_boot_text(unit)), timeout_s=120, what="the boot's note line", step_s=0.5)
    boot = NOTE_BOOT.search(_boot_text(unit))
    # M touched nothing: the words are still X's, and the entry they name is not this one.
    assert NOTE_WORDS.findall(_log(unit)[start:]) == [seq] and not NOTE_CHANGE.search(_log(unit)[start:].split(BANNER)[0])
    print(f"6.6 downgrade and back: {boot.group(0).strip()}")
    assert boot.group(2) == "stale", boot.group(0)
    wait_status(unit, ("paused",), "the sleeping controller reported", 120)
    assert state_doc(unit)["status"]["paused_by"] == "user_pause"
    _wait_boot_ms(unit, 60_000)
    _held_asleep(_boot_text(unit))
    assert sim_state(unit) == ASLEEP


def test_scenario_relay_log_has_no_forbidden_frame(unit):
    """I10 over the whole module: no `$SC n M`, `$FF <safety> 0`, `$Z0`, `$FF E`, `$FC` in the relay log."""
    relay = relay_text(unit)
    assert len(relay) > 1000
    assert not forbidden_frames(relay), forbidden_frames(relay)
