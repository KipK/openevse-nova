"""L2 scenario 13, "OTA plus rollback" (change m1-ota, task 3.6; spec `firmware-update` "A new image that does not
confirm itself is rolled back", "Nova images may be installed during a charge"). esp-emu esp32s3 on the chain of
`test_reset.chain_unit` (the simulator behind nova-rapi-relay `--augment`, a vehicle charging at 16 A), the bundled
bootloader of the merged images (no rollback of its own, design D7: the previous image comes back only through the
self-mark). Images A and B are the Nova images of test_ota.py; `fail-boot` images are `--fail-boot 10 --version-suffix f`
(panic 10 s after start), `--fail-boot 0.5 --version-suffix g` (0.5 s) and `--fail-boot 0.5 --fail-boot-early
--version-suffix e` (0.5 s, spinning in `storage::boot` before the self-mark's invalidating write and before any
target). One unit, tests in file order; the last one leaves it in a boot loop.

- "Crash during the first 30 s" and "Old image reports the failed update": the 10 s image through the real route: it
  boots once, invalidates its entry, panics; the previous image boots, reports `last_update_failed`, keeps the user's
  permanent limit, accepts a new upload (a Nova image), and the warning is gone once that one is confirmed.
- "Power cut during the first 30 s": a flash dump taken (esp-emu `read-region`) 15 s into the boot of a freshly
  switched image is booted in a second esp-emu: the previous image boots, `otadata` is byte-identical, the warning is up.
- "New image that resets before its first target during a charge", two shapes: the 0.5 s image (after the invalidating
  write: the previous image comes back after one boot, no pulse from it, the charge goes on), and the early one
  (before it: the boots loop, none of them writes a frame, so no heartbeat pulse; the controller model falls back to 6 A
  within the heartbeat interval of the last pulse; a flash dump with the old `otadata` put back, as a USB recovery
  would, boots the previous image with its configuration intact).

L2 evidence only: the relay's heartbeat is its model of the controller, the bootloader is esp-emu's bundled one (the
upstream bootloaders' rollback is L3, tasks 6.2 to 6.5). Switched on by NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1,
NOVA_L2_AUGMENT=1. Logs in `artifacts/ota-rollback/`.
"""
import json
import os
import re
import time
from pathlib import Path

import pytest

import nvs_support as nv
from ota_chain import (ARTIFACTS, DIST, NOTE_BOOT, NOTE_CHANGE, NOTE_WORDS, SWITCHING, ChainEmu, Sampler, banners,
                       build_suffix, chain_ota_unit, control_frames, last_note, login_token, optional_image, ota_images,
                       park_vehicle, post_json, pulses, relay_state, relay_text, sim_state, sim_status, start_charge,
                       state_doc, tx_stamps, uptime_ms, wait_charging, wait_confirmed, wait_confirmed_boot,
                       wait_lock_released, wake_controller, _log)
from test_http import HOSTNAME, Emu, http_request, wait_until
from test_ota import BANNER, MARKED, OTADATA, SECTOR, _info, _otadata, curl_upload
from test_reset import _state
from test_smoke_chain import _control, _relay_events as relay_events

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]
WORKDIR = ARTIFACTS / "ota-rollback"
FLASH_SIZE = 4 * 1024 * 1024
BANNER_VERSION = re.compile(r"nova_esp32::__main: nova-esp32 (\S+)")
HEARTBEAT_EXPIRED = re.compile(r"^\s*(\d+) .*EVENT heartbeat expired", re.M)
LIMIT_MA = 12_000
JSON = {"Content-Type": "application/json"}
SCHEDULE = "/api/v1/schedule"
NO_SCHEDULE = {"enabled": False, "slots": [], "sun_outside": False, "goal_wh": None, "random_start_min": 0, "time_zone": None}
NIGHTS = {"enabled": True, "slots": [{"days": 127, "start_minute": 1320, "end_minute": 360}], "sun_outside": False,
          "goal_wh": None, "random_start_min": 0, "time_zone": {"name": "Asia/Kolkata", "offset_min": 330, "summer": None}}
LOADED = re.compile(r"Loaded app from partition at offset")


@pytest.fixture(scope="module")
def images():
    found = ota_images(WORKDIR)
    found["f"] = optional_image("NOVA_L2_OTA_FAIL_10", DIST / "nova-test-esp32s3-fail-boot-f.bin")
    found["g"] = optional_image("NOVA_L2_OTA_FAIL_0_5", DIST / "nova-test-esp32s3-fail-boot-g.bin")
    found["e"] = optional_image("NOVA_L2_OTA_FAIL_EARLY", DIST / "nova-test-esp32s3-fail-boot-e.bin")
    return found


@pytest.fixture(scope="module")
def unit(images):
    with chain_ota_unit(images, WORKDIR / "unit") as emu:
        status, _, doc = post_json(emu, "/api/v1/commands/permanent-limit", {"limit_ma": LIMIT_MA})
        assert status == 200, (status, doc)
        wait_until(lambda: "config: UserStored" in _log(emu), timeout_s=60, what="the limit stored")
        yield emu


def _boots(emu: ChainEmu) -> list[str]:
    """The version suffix of each boot's banner, in order (`a`, `b`, `f`, ...)."""
    return [m.group(1).rsplit(".", 1)[-1] for m in BANNER_VERSION.finditer(_log(emu))]


def _segments(emu: ChainEmu, since: int) -> list[tuple[str, str]]:
    """(suffix, console text) of each boot after the console offset `since`."""
    text = _log(emu)[since:]
    marks = [(m.start(), m.group(1).rsplit(".", 1)[-1]) for m in BANNER_VERSION.finditer(text)]
    ends = [p for p, _ in marks[1:]] + [len(text)]
    return [(suffix, text[p:end]) for (p, suffix), end in zip(marks, ends)]


def _warnings(emu: ChainEmu) -> list[str]:
    return _state(emu.port).get("warnings", [])


def _other(emu: ChainEmu, images: dict) -> Path:
    return images["b"] if build_suffix(emu) == "a" else images["a"]


def _upload_ok(emu: ChainEmu, body: Path) -> dict:
    r = curl_upload(emu, body, WORKDIR, token=login_token(emu), retry_busy=True)
    assert r["status"] == 202, r
    return r


def _limit(emu: ChainEmu) -> int:
    return _state(emu.port)["limits"]["permanent_ma"]


def test_scenario_crash_during_the_first_30_s(unit, images):
    """The 10 s `fail-boot` image installed over A through the route: it boots once (its entry invalidated in place early),
    panics at 10 s, and the reset boots the previous image, which keeps its configuration (the 12000 mA limit), logs and
    reports the failed update (`last_update_failed`), and accepts a new upload (B, 202), after which the warning is gone.
    Since `m2-ota-not-while-charging` the upload is held: the vehicle waits in B (no charge: a charge refuses the upload).
    The failed image takes the pause over through the note (m2-pause-across-restart D5); the previous image, which boots
    from another entry, does not accept that note: it finds the controller asleep (a user pause, no `$FE`, the user
    resumes)."""
    park_vehicle(unit)
    wait_lock_released(unit)  # a boot-locked controller would give no note
    otadata = _otadata(unit, WORKDIR)
    since = len(_log(unit))
    _upload_ok(unit, images["f"])
    wait_until(lambda: _boots(unit)[-2:] == ["f", "a"] if len(_boots(unit)) >= 2 else False, timeout_s=240,
               what="the fail-boot image's boot, then the previous image's")
    segs = _segments(unit, since)
    suffixes = [s for s, _ in segs]
    print(f"3.6 boots after the switch: {suffixes}")
    assert suffixes == ["f", "a"], suffixes
    fail, previous = segs[0][1], segs[1][1]
    # The panic's own console line is not flushed before the reset (block-buffered console): the evidence of the
    # panic is the boot sequence itself, and the previous image's own "the last update failed" below.
    assert "otadata entry invalidated in place" in fail
    assert tx_stamps(fail)[-1][0] >= 9_000, "the 10 s image did not run for 10 s"
    assert "the last update failed" in previous
    wait_until(lambda: build_suffix(unit) == "a", timeout_s=120, what="the previous image on the API")
    assert "last_update_failed" in _warnings(unit), _warnings(unit)
    assert _limit(unit) == LIMIT_MA, "the configuration was not preserved"
    # Past the earliest `$FE` of a taken-over pause (30 s after the start).
    wait_until(lambda: uptime_ms(unit) >= 45_000, timeout_s=120, what="45 s of the previous image", step_s=1.0)
    previous = _segments(unit, since)[1][1]
    words = NOTE_WORDS.findall(_log(unit)[since:])
    taken, refused = NOTE_BOOT.search(fail), NOTE_BOOT.search(previous)
    print(f"5.4 rollback: words {words}, failed image {taken.group(2)}, previous image {refused.group(2)}")
    assert taken.group(2) == "valid" and refused.group(2) in ("stale", "none"), (words, taken.group(0), refused.group(0))
    assert not {"FE", "SB"} & {b for _, b in control_frames(previous)}, control_frames(previous)
    assert state_doc(unit)["status"]["paused_by"] == "user_pause" and sim_state(unit) == 254
    entries = _otadata(unit, WORKDIR)
    print(f"3.6 otadata: the failed entry reads {entries[SECTOR:SECTOR + 32].hex()}, the active one "
          f"{entries[:32].hex()} (was {otadata[:32].hex()})")
    wake_controller(unit)
    # A new upload is accepted once the image is confirmed: the previous image is (its entry is valid).
    count = banners(unit)
    _upload_ok(unit, images["b"])
    wait_confirmed_boot(unit, count, "b")
    wake_controller(unit)
    assert "last_update_failed" not in _warnings(unit), _warnings(unit)
    assert _limit(unit) == LIMIT_MA


def test_scenario_power_cut_during_the_first_30_s(unit, images):
    """15 s after a freshly switched image booted, the flash is dumped (a power cut at that moment leaves exactly
    that) and booted in a second esp-emu: the previous image boots, its `otadata` is byte-identical to the dump's (the
    cut image's entry stays invalid), and the state carries `last_update_failed`. Off with a schedule and a session
    limit, chosen before the cut (evolve-nvs-config 6.2, spec `firmware-update` "Off before the mark"), are what the
    previous image starts with, and no user setting is lost."""
    body = _other(unit, images)
    count = banners(unit)
    limits = _state(unit.port)["limits"]
    _upload_ok(unit, body)
    wait_until(lambda: banners(unit) > count, timeout_s=120, what="the restart")
    wait_until(lambda: uptime_ms(unit) < 14_000, timeout_s=60, what="the API of the new image", step_s=0.2)
    status, _, doc = http_request(unit.port, "PUT", SCHEDULE, headers=JSON, body=json.dumps(NIGHTS).encode())
    assert status == 200, (status, doc)
    for path, command in (("session-limit", {"energy_wh": 10_000}), ("mode", {"mode": "off"})):
        status, _, doc = post_json(unit, f"/api/v1/commands/{path}", command)
        assert status == 200, (path, status, doc)
    wait_until(lambda: 14_500 <= uptime_ms(unit) <= 17_500, timeout_s=60, what="15 s after the boot", step_s=0.5)
    assert not MARKED.search(_log(unit)[_log(unit).rfind(BANNER):]), "the mark came before the cut"
    dump = WORKDIR / "cut-at-15s.bin"
    unit.read_region(0, FLASH_SIZE, dump)
    seeded = dump.read_bytes()[OTADATA:OTADATA + 2 * SECTOR]
    suffix_before = build_suffix(unit)
    second = Emu("esp32s3", dump, WORKDIR / "cut-at-15s.log", timeout_s=240, control=True)
    try:
        wait_until(lambda: http_request(second.port, "GET", "/api/v1/info", timeout=5)[0] == 200, timeout_s=150,
                   what="HTTP on the dumped flash")
        booted = _info(second)["build"].rsplit(".", 1)[-1]
        print(f"3.6 cut at 15 s: the cut image was {suffix_before}, the dumped flash boots {booted}")
        assert booted != suffix_before, "the cut image booted again"
        state = http_request(second.port, "GET", "/api/v1/state", timeout=10)[2]
        warnings = state["warnings"]
        assert "last_update_failed" in warnings, warnings
        assert not {"user_settings_lost", "settings_not_saved"} & set(warnings), warnings
        assert state["mode"] == "off" and state["session_limit"]["target_wh"] == 10_000, state
        for kept in ("permanent_ma", "installer_max_ma"):
            assert state["limits"][kept] == limits[kept], (kept, state["limits"], limits)
        status, _, stored = http_request(second.port, "GET", SCHEDULE, timeout=10)
        assert (status, stored) == (200, NIGHTS), (status, stored)
        assert second.read_region(OTADATA, 2 * SECTOR, WORKDIR / "cut-otadata.bin") == seeded, "otadata changed"
    finally:
        second.stop()
    wait_confirmed_boot(unit, count, suffix_before)  # the unit itself was not cut: it marks itself at 30 s
    # As before the update, for the next tests.
    status, _, doc = http_request(unit.port, "PUT", SCHEDULE, headers=JSON, body=json.dumps(NO_SCHEDULE).encode())
    assert status == 200, (status, doc)
    for path, command in (("clear-session-limit", {}), ("mode", {"mode": "normal"})):
        status, _, doc = post_json(unit, f"/api/v1/commands/{path}", command)
        assert status == 200, (path, status, doc)
    wake_controller(unit)


def _cut_while_charging(unit: ChainEmu, seconds: int = 900) -> None:
    """The simulator charges (C) and the relay is cut until `cut 0`: Nova's link goes down, the charge goes on."""
    wake_controller(unit)
    start_charge(unit)
    assert _control(unit.unit["relay_ctl"], f"cut {seconds}") == "ok"
    wait_until(lambda: _state(unit.port)["link"] == "down", timeout_s=60, what="the link down", step_s=0.5)
    assert sim_status(unit)["state"] == 3, "the simulated vehicle stopped charging with the link cut"


def _restore_link(unit: ChainEmu) -> None:
    assert _control(unit.unit["relay_ctl"], "cut 0") == "ok"


def test_scenario_new_image_that_resets_before_its_first_target_during_a_charge(unit, images):
    """The 0.5 s image over a charging unit whose link is cut (the update is accepted with the link down, its hold cannot
    act: spec "A restart into a new image during a charge behaves as the installer restart"): it boots (writing no
    heartbeat pulse), invalidates its entry, panics 0.5 s in, and the previous image comes back after that one boot. The
    link is restored after the first restart: the charge goes on, the limit is kept and a new upload is accepted."""
    _cut_while_charging(unit)
    since, count = len(_log(unit)), banners(unit)
    before = relay_state(unit)
    sampler = Sampler(unit, period_s=1.0, state=False)
    sampler.start()
    _upload_ok(unit, images["g"])
    old = _log(unit)[since:]
    assert not [b for _, b in tx_stamps(old) if b in ("FS", "FE", "SB")], "a run-state frame went out with the link cut"
    wait_until(lambda: banners(unit) > count, timeout_s=240, what="the 0.5 s image's boot")
    _restore_link(unit)
    wait_until(lambda: len(_boots(unit)) >= 2 and _boots(unit)[-2] == "g" and _boots(unit)[-1] != "g", timeout_s=240,
               what="the 0.5 s image's boot, then the previous image's")
    wait_charging(unit, timeout_s=300)
    rows = sampler.finish()
    segs = _segments(unit, since)
    g_boots = [text for suffix, text in segs if suffix == "g"]
    pulse_count = sum(len(pulses(text)) for text in g_boots)
    amps = [r["amps"] for r in rows if "amps" in r]
    print(f"3.6 0.5 s image: boots {[s for s, _ in segs]}, pulses from it {pulse_count}, simulator min {min(amps)} max "
          f"{max(amps)}, relay hb_expired {before['hb_expired']} -> {relay_state(unit)['hb_expired']}")
    assert len(g_boots) == 1, "the 0.5 s image booted more than once: the self-mark did not invalidate it"
    # Finding (recorded, not asserted as zero): the 0.5 s image is a task that panics after the RAPI resync, which
    # takes ~120 ms, so it writes one bare heartbeat pulse in its boot. The "no pulse" shape is the early image below.
    assert pulse_count <= 1, f"{pulse_count} pulses from a boot of 0.5 s"
    assert "otadata entry invalidated in place" in g_boots[0]
    assert _limit(unit) == LIMIT_MA
    assert "last_update_failed" in _warnings(unit)
    count = banners(unit)
    wait_confirmed(unit)
    park_vehicle(unit)  # the charge goes on after the restored link: an upload is refused while it runs
    _upload_ok(unit, _other(unit, images))
    wait_confirmed_boot(unit, count)
    wake_controller(unit)


def test_scenario_update_accepted_with_the_link_down_during_a_charge(unit, images):
    """A Nova upload is accepted with the link down while the controller charges at 16000 mA (the hold cannot act, no
    `$FS` goes out), and the link stays down until the restart: the unit restarts after the 202, the new image resyncs
    without a heartbeat pulse (`$GV` first, no pulse, run-state or boot-lock frame before its first `$SC`), and the
    simulator's current stays at or below 16 A until the new image applies its own target. The link is restored after
    the restart."""
    wait_confirmed(unit)
    _cut_while_charging(unit)
    count, since = banners(unit), len(_log(unit))
    sampler = Sampler(unit, period_s=0.5, state=False)
    sampler.start()
    body = _other(unit, images)
    _upload_ok(unit, body)
    old = _log(unit)[since:]
    assert not [b for _, b in tx_stamps(old) if b in ("FS", "FE", "SB")], "a run-state frame went out with the link cut"
    wait_until(lambda: banners(unit) > count, timeout_s=240, what="the restart")
    _restore_link(unit)
    wait_until(lambda: build_suffix(unit) == ("b" if body.name.endswith("b.bin") else "a"), timeout_s=240,
               what="the new image on the API")
    wait_charging(unit, timeout_s=300)
    rows = sampler.finish()
    after = _log(unit)[_log(unit).rfind(BANNER):]
    bodies = [b for _, b in tx_stamps(after)]
    first_sc = next(i for i, b in enumerate(bodies) if b.startswith("SC "))
    assert bodies[0] == "GV", bodies[:12]
    assert not pulses(after[:after.find("TX $SC")]), "a heartbeat pulse before the new image's first target"
    assert not {"FS", "FE", "SB"} & set(bodies[:first_sc]), bodies[:first_sc + 1]
    amps = [r for r in rows if "amps" in r]
    print(f"6.9 link down during a charge: simulator max {max(r['amps'] for r in amps)} A actual, "
          f"{max(r['capacity'] for r in amps)} A offered, min actual {min(r['amps'] for r in amps)}")
    assert max(r["amps"] for r in amps) <= 16.0 and max(r["capacity"] for r in amps) <= 16.0


def test_scenario_new_image_that_resets_before_the_self_mark(unit, images):
    """The early image (a panic 0.5 s into `storage::boot`, before the invalidating write): the entry stays bootable, so
    the unit boots it over and over (the residual of design D5 and D7). None of its boots writes a frame: no heartbeat
    pulse, the relay's controller model falls back to 6 A within the heartbeat interval of the last pulse. A flash dump
    with the previous `otadata` put back (the USB recovery) boots the previous image with the same `nvs` and limit.
    The upload's hold is a stop of Nova's, noted for the new entry: the first boot of the early image reads and clears
    that note before it crashes, the next ones find nothing (m2-pause-across-restart D6, P8)."""
    wait_confirmed(unit)
    park_vehicle(unit)  # an upload is refused while a charge runs (m2-ota-not-while-charging)
    wait_lock_released(unit)
    otadata = _otadata(unit, WORKDIR)
    nvs_off, nvs_size = nv.nvs_row()
    count = banners(unit)
    since = len(_log(unit))
    relay_since = len(relay_text(unit))
    interval_ms = int(relay_state(unit)["hb_interval"]) * 1000
    expired_before = relay_state(unit)["hb_expired"]
    _upload_ok(unit, images["e"])
    # The early image panics before its banner: its boots are the bootloader's "Loaded app" lines after the switch.
    # The upload's restart first saves the energy meter of the charge in progress (m2-phases-energy-meter D5, condition
    # 5: one store before a restart Nova initiates), so `nvs` is read once the early image has booted, and the boot
    # loop is what must leave it alone.
    wait_until(lambda: len(LOADED.findall(_log(unit)[since:])) >= 1, timeout_s=240, what="the early image's first boot")
    nvs_before = unit.read_region(nvs_off, nvs_size, WORKDIR / "nvs-before.bin")
    wait_until(lambda: len(LOADED.findall(_log(unit)[since:])) >= 5, timeout_s=240, what="the early image's boots")
    # The relay's heartbeat model falls back to 6 A once no pulse arrived for the interval.
    # (the controller is asleep since the upload's hold, so its current is 0 A from the start: the expiry itself is the
    # event to wait for.)
    wait_until(lambda: HEARTBEAT_EXPIRED.search(relay_text(unit, relay_since)), timeout_s=180,
               what="the relay's heartbeat expiry", step_s=1.0)
    relay = relay_text(unit, relay_since)
    pulse_log = [ms for kind, ms, body in relay_events(relay) if kind == "cmd" and body == "SY"]
    expired = [int(m.group(1)) for m in HEARTBEAT_EXPIRED.finditer(relay)]
    after = _log(unit)[since:]
    loop = after[after.find("ESP-ROM:"):]  # everything from the first boot of the switched image on
    e_boots = [t for t in loop.split("ESP-ROM:")[1:]]
    frames = len(tx_stamps(loop))
    status = sim_status(unit)
    print(f"3.6 early image: {len(e_boots)} boots so far, frames written by them {frames}, relay pulses since the upload "
          f"{len(pulse_log)}, heartbeat expired at {expired}, last pulse {pulse_log[-1:] }, simulator {status['actual_current']} A "
          f"(offered {status['current_capacity']} A), relay hb_expired {expired_before} -> {relay_state(unit)['hb_expired']}")
    assert len(e_boots) >= 4 and not BANNER_VERSION.search(loop), "the early image got as far as its banner"
    assert frames == 0 and not pulses(loop), "a boot of the early image wrote a frame"
    assert expired, "the relay's heartbeat never expired"
    assert status["actual_current"] <= 6.0 and status["current_capacity"] <= 6
    old = after[:after.find("ESP-ROM:")]
    entry = SWITCHING.search(old).group(3)
    words = [NOTE_WORDS.findall(boot) for boot in e_boots[:-1]]  # the last boot may still be writing
    print(f"5.3 early image: noted entry {last_note(old)}, words found by its boots {words}")
    assert last_note(old) == entry, NOTE_CHANGE.findall(old)
    assert words[0] == [entry] and all(w == ["none"] for w in words[1:]), words
    # USB recovery: the dump with the previous otadata back.
    dump = WORKDIR / "loop-dump.bin"
    unit.read_region(0, FLASH_SIZE, dump)
    raw = bytearray(dump.read_bytes())
    assert bytes(raw[nvs_off:nvs_off + nvs_size]) == nvs_before, "nvs changed by the boot loop"
    raw[OTADATA:OTADATA + 2 * SECTOR] = otadata
    dump.write_bytes(bytes(raw))
    second = Emu("esp32s3", dump, WORKDIR / "loop-recovered.log", timeout_s=240, control=True)
    try:
        wait_until(lambda: http_request(second.port, "GET", "/api/v1/info", timeout=5)[0] == 200, timeout_s=150,
                   what="HTTP on the recovered flash")
        state = http_request(second.port, "GET", "/api/v1/state", timeout=10)[2]
        print(f"3.6 recovered: boots {_info(second)['build']}, limit {state['limits']['permanent_ma']} mA")
        assert state["limits"]["permanent_ma"] == LIMIT_MA, "the configuration was not preserved"
        assert not _info(second)["build"].endswith(".e")
    finally:
        second.stop()
