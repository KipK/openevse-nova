"""L2: the running image is marked valid after 30 s of healthy running (change m1-firmware-integration,
task 6.3, design D9 "Image validity", spec `firmware-runtime`): the `config` task, the one flash owner,
writes the `otadata` state of the running slot (`nvs_map::otadata` on the parked flash: one sector erase and one 32-byte write).

Each test copies the merged image of NOVA_L2_IMAGE, seeds `otadata` with the entry an OTA switch under a
rollback-capable bootloader leaves (sequence 1 = `ota_0`, the slot the merged image runs from, state
`PendingVerify`), puts an `nvs` image in, and boots it in esp-emu alone with `--save-state`: esp-emu writes
the final flash back over the copy, so `otadata` is read back from the flash bytes (design D15). A second
boot of the saved flash is the restart. The restart during the mark (task 10.1) runs on the full chain of
test_reset.py instead, which needs the API (NOVA_L2_HTTP and NOVA_L2_CONTROL too); its restart is esp-emu's own reset,
so it is checked on the console of the restarted unit.

Self-mark (m1-ota design D7, tests at the end): a switch leaves the new entry `Undefined`; the running image
writes `Invalid` over its word in place early in boot and `Valid` at 30 s, so a crash or a power cut in between boots
the previous image under the bundled bootloader, which has no rollback of its own.

What is NOT shown here: the behaviour under the upstream bootloaders (Arduino core 2 / IDF 4.4 on 4 MB
units, IDF 5.x on 16 MB units), which only hardware shows (task 9.6, L3), and a power cut inside the
sector rewrite. The unit tests of the gate (30 s, stalls, latch) are `crates/api/src/validity.rs` (L1).

Switched on by NOVA_L2_CONFIG=1 (ci-run.sh sets it for `nova` images). esp32s3 only: on the classic chip
esp-emu blocks core 0 in the Wi-Fi setup, so the `config` task never runs. L2 evidence only.
"""
import os
import re
import shutil
import struct
import time
import zlib
from pathlib import Path

import pytest

import nvs_support as nv
from nvs_support import SECTOR, boot, copy_with_nvs, damage_last_item, nova_nvs_image
from test_http import AP_ADDRESS, DEFAULT_AP_PSK, Emu, _info_ok, http_request_retry, wait_until
from test_reset import BANNER, RESTART, _log, _post, _wait_reboot, chain_unit
from test_smoke_chain import _control

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_CONFIG") != "1", reason="NOVA_L2_CONFIG not set")

SUBTYPE_OTA_DATA = 0
STATE_NEW, STATE_PENDING, STATE_VALID = 0, 1, 2
MARKED = re.compile(r"^\s*(\d+) INFO\s+nova_esp32::validity: image: running slot marked valid after 30 s of "
                    r"healthy running \(otadata PendingVerify -> Valid, one sector erased\)$", re.M)
MARKED_ANY = "image: running slot marked valid"
MARKED_END = "(otadata PendingVerify -> Valid, one sector erased)"  # the end of the line: nothing left to cut


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def image() -> Path:
    path = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not path.is_file():
        _missing(f"firmware image not found: {path} (set NOVA_L2_IMAGE)")
    if shutil.which("esp-emu") is None:
        _missing("esp-emu not on PATH")
    if shutil.which("cargo") is None:
        _missing("cargo not on PATH (needed to run tools/nova-nvs)")
    return path


@pytest.fixture(scope="module")
def chip(image: Path) -> str:
    chip = os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")
    if chip == "esp32":
        pytest.skip("esp32 emu image: esp-emu blocks core 0 in the Wi-Fi setup, so the config task never runs")
    return chip


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "image-validity"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


# --- otadata ------------------------------------------------------------------------------------------------

def _otadata(flash: bytes) -> tuple[int, int]:
    rows = [(off, size) for kind, sub, off, size, _, _ in nv.read_table_bytes(flash)
            if (kind, sub) == (nv.TYPE_DATA, SUBTYPE_OTA_DATA)]
    assert len(rows) == 1, "one otadata partition expected"
    return rows[0]


def _entry(seq: int, state: int) -> bytes:
    """An `esp_ota_select_entry_t`: sequence, 20 label bytes, state, CRC32 of the sequence alone (the ROM's
    `crc32_le(UINT32_MAX, ..)`, which is zlib's with that start value; 1 gives 0x4743989A)."""
    return struct.pack("<I20sII", seq, b"\xFF" * 20, state, zlib.crc32(struct.pack("<I", seq), 0xFFFFFFFF))


def seed_otadata(flash: Path, state: int, seq: int = 1) -> None:
    """Erased `otadata` (both sectors) with entry 0 as an OTA switch to `ota_0` leaves it."""
    off, size = _otadata(flash.read_bytes())
    nv.place(flash, off, _entry(seq, state).ljust(SECTOR, b"\xFF") + b"\xFF" * (size - SECTOR))


def read_entries(flash: bytes) -> list[tuple[int, int, int]]:
    """(sequence, state, crc) of the two entries, `None`-like (0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF) if erased."""
    off, _ = _otadata(flash)
    out = []
    for at in (off, off + SECTOR):
        seq, _label, state, crc = struct.unpack_from("<I20sII", flash, at)
        out.append((seq, state, crc))
    return out


def _fresh_unit(image: Path, workdir: Path, name: str, state: int = STATE_PENDING) -> Path:
    """A blank `nvs` (a freshly formatted map: every record absent, so readable) and a pending `otadata`."""
    flash = copy_with_nvs(image, workdir, name, b"\xFF" * nv.nvs_row()[1])
    seed_otadata(flash, state)
    return flash


def _run(chip: str, flash: Path, log: Path, *extra: str) -> tuple[str, bytes]:
    """One saved boot; returns the console and the flash before it."""
    before = flash.read_bytes()
    return boot(chip, flash, log, *extra, save_state=True, wall_s=240), before


def _changed_outside(before: bytes, after: bytes, allowed: list[tuple[int, int]]) -> list[int]:
    return [i for i in range(len(before)) if before[i] != after[i] and not any(a <= i < b for a, b in allowed)]


# --- scenarios ------------------------------------------------------------------------------------------------

def test_scenario_first_start_after_an_ota_switch(image, chip, workdir):
    """A healthy start from a slot pending verification: 30 s after the stretch began the slot is marked
    valid through the flash owner (the log line), `otadata` reads back valid (same sequence, same CRC, the
    other entry untouched), nothing else in the flash moved but the `nvs` partition, and the restart finds
    the state settled: no second write."""
    flash = _fresh_unit(image, workdir, "ota-switch")
    text, before = _run(chip, flash, workdir / "ota-switch-1.log", "--timeout", "45s")
    marked = MARKED.search(text)
    assert marked, "no 'marked valid' line"
    # Not before 30 s of healthy running: the HTTP server listens at about the time `all-spawned` is logged.
    spawned = re.search(r"^\s*(\d+) INFO\s+nova_esp32::heap: HEAP all-spawned", text, re.M)
    assert spawned and int(marked.group(1)) - int(spawned.group(1)) >= 29_000, \
        f"marked too early: {spawned and spawned.group(1)} -> {marked.group(1)} ms"
    assert "image: marking the running slot valid failed" not in text
    # The mark keeps its buffers off the stack (32-byte reads; no 4 KiB sector copy, design D14): a
    # sample logged after the mark (every 10 s) must stay under 75 % of the classic chip's 32 KB floor.
    samples = [(int(t), int(hw)) for t, hw in re.findall(
        r"^\s*(\d+) INFO\s+nova_esp32::stack: STACK main high-water: (\d+) of", text, re.M)]
    assert any(t > int(marked.group(1)) for t, _ in samples), "no stack sample after the mark"
    top = max(hw for _, hw in samples)
    assert top <= 24_576, f"main stack high-water {top} B"

    after = flash.read_bytes()
    seed = read_entries(before)
    entries = read_entries(after)
    assert entries[0] == (seed[0][0], STATE_VALID, seed[0][2]), f"selected entry {entries[0]} from {seed[0]}"
    assert entries[1] == seed[1], "the other otadata sector was touched"
    off, size = _otadata(before)
    nvs_off, nvs_size = nv.nvs_row()
    assert not _changed_outside(before, after, [(off, off + size), (nvs_off, nvs_off + nvs_size)]), \
        "the flash changed outside otadata and nvs"
    assert after[off + 32:off + SECTOR] == b"\xFF" * (SECTOR - 32), "the rest of the sector must stay erased"

    # The restart: the saved flash boots again and its own read of otadata says valid; no write.
    text2, before2 = _run(chip, flash, workdir / "ota-switch-2.log", "--timeout", "45s")
    assert re.search(r"image: otadata state Valid, nothing to mark", text2), "the restart did not read it as valid"
    assert MARKED_ANY not in text2
    assert flash.read_bytes()[off:off + size] == before2[off:off + size], "otadata written on the restart"


def test_scenario_state_that_needs_no_confirmation_is_left_alone(image, chip, workdir):
    """A slot the bootloader does not track (state undefined, a bootloader without rollback) costs no
    erase: otadata is byte-identical after the run."""
    flash = _fresh_unit(image, workdir, "undefined", state=0xFFFFFFFF)
    text, before = _run(chip, flash, workdir / "undefined.log", "--exit-on", "nothing to mark", "--timeout", "90s")
    assert re.search(r"image: otadata state Undefined, nothing to mark", text)
    off, size = _otadata(before)
    assert flash.read_bytes()[off:off + size] == before[off:off + size]


def test_scenario_blank_otadata_is_never_marked(image, chip, workdir):
    """No OTA slot ever selected (a USB flash): the emulated bootloader initialises `otadata` itself
    ("Set actual ota_seq=1", state valid, as the ESP-IDF bootloader does), so the image finds nothing to
    confirm and writes nothing: the entry is the bootloader's, byte for byte. (The blank-record path of
    the image, `NoOtaSlot`, is `nvs_map::otadata` L1.)"""
    flash = copy_with_nvs(image, workdir, "blank-otadata", b"\xFF" * nv.nvs_row()[1])
    off, size = _otadata(flash.read_bytes())
    nv.place(flash, off, b"\xFF" * size)
    text, before = _run(chip, flash, workdir / "blank-otadata.log", "--exit-on", "nothing to mark", "--timeout", "90s")
    assert "boot: Set actual ota_seq=1 in otadata[0]" in text
    assert re.search(r"image: otadata state Valid, nothing to mark", text)
    assert MARKED_ANY not in text
    after = flash.read_bytes()
    assert read_entries(after)[0] == (1, STATE_VALID, zlib.crc32(struct.pack("<I", 1), 0xFFFFFFFF)), \
        "otadata is not the bootloader's own entry"
    assert read_entries(after)[1] == (0xFFFFFFFF, 0xFFFFFFFF, 0xFFFFFFFF), "the other otadata sector was written"


def test_scenario_selected_slot_that_is_not_running_is_not_marked(image, chip, workdir):
    """The bootloader fell back: `otadata` selects `ota_1` (sequence 2, still awaiting confirmation) while
    the image runs from `ota_0`. It is not ours to confirm: warning, `otadata` byte-identical."""
    flash = _fresh_unit(image, workdir, "fell-back")
    seed_otadata(flash, STATE_PENDING, seq=2)
    text, before = _run(chip, flash, workdir / "fell-back.log", "--exit-on", "not marked valid", "--timeout", "90s")
    assert re.search(r"image: the slot otadata selects \(0x1f0000\) is not the running one \(0x10000\), not marked valid", text)
    assert MARKED_ANY not in text
    off, size = _otadata(before)
    assert flash.read_bytes()[off:off + size] == before[off:off + size], "otadata written"


def test_scenario_torn_inactive_entry_is_ignored(image, chip, workdir):
    """The other entry is garbage (a torn write: bad CRC): it is ignored, not fatal, and the active entry
    is confirmed in place, the garbage left as it was."""
    flash = _fresh_unit(image, workdir, "torn-inactive")
    off, _ = _otadata(flash.read_bytes())
    torn = bytearray(_entry(7, STATE_NEW))
    torn[28] ^= 0x01
    nv.place(flash, off + SECTOR, bytes(torn).ljust(SECTOR, b"\xFF"))
    text, before = _run(chip, flash, workdir / "torn-inactive.log", "--exit-on", MARKED_END, "--timeout", "90s")
    assert MARKED_ANY in text and MARKED_END in text
    after = flash.read_bytes()
    assert read_entries(after)[0][1] == STATE_VALID
    assert after[off + SECTOR:off + 2 * SECTOR] == before[off + SECTOR:off + 2 * SECTOR], "the torn entry was touched"


def test_scenario_image_that_cannot_read_its_configuration(image, chip, workdir):
    """A corrupted storage map (read-only from boot): no mark, not even after 30 s, and `otadata` is
    byte-identical after the run."""
    good = nova_nvs_image(workdir, "corrupted", ["--installer-max-ma", "16000", "--phases", "1", "--user-off"]).read_bytes()
    damaged = bytearray(good)
    assert damaged[3 * SECTOR + 100] == 0xFF
    damaged[3 * SECTOR + 100] = 0x7F  # a byte in a page that must be blank (nvs-map: latched)
    flash = copy_with_nvs(image, workdir, "corrupted", bytes(damaged))
    seed_otadata(flash, STATE_PENDING)
    text, before = _run(chip, flash, workdir / "corrupted.log", "--timeout", "45s")
    assert "nvs: storage corrupted" in text and "storage=read-only" in text
    assert "image: not marked valid: the storage is read-only or absent" in text
    assert MARKED_ANY not in text and "otadata state" not in text
    off, size = _otadata(before)
    assert flash.read_bytes()[off:off + size] == before[off:off + size], "otadata written"
    assert read_entries(flash.read_bytes())[0][1] == STATE_PENDING


def test_scenario_image_with_an_unreadable_record(image, chip, workdir):
    """A record whose newest item is damaged on an otherwise healthy map: the map is writable, one record
    is unreadable, and the image is not marked valid."""
    good = nova_nvs_image(workdir, "unreadable", ["--installer-max-ma", "16000", "--phases", "1", "--user-off"]).read_bytes()
    flash = copy_with_nvs(image, workdir, "unreadable", damage_last_item(good))
    seed_otadata(flash, STATE_PENDING)
    text, before = _run(chip, flash, workdir / "unreadable.log", "--timeout", "45s")
    assert re.search(r"config: \w+ Unreadable", text), "the damaged record must read as unreadable"
    assert "storage=writable" in text, "this scenario is about a record, not the map"
    assert "image: not marked valid: a stored record is unreadable" in text
    assert MARKED_ANY not in text
    off, size = _otadata(before)
    assert flash.read_bytes()[off:off + size] == before[off:off + size], "otadata written"


# The `config-delay` hook, between the erase and the write: above the 10 s restart bound, so a request that
# arrives late in the window still finds the old code giving up inside it (safety review of 10.1).
MARK_PAUSE_MS = 15000
ERASED = f"hooks: otadata erased, the mark waits {MARK_PAUSE_MS} ms before its write"


@pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1" or os.environ.get("NOVA_L2_CONTROL") != "1",
                    reason="NOVA_L2_HTTP and NOVA_L2_CONTROL not set")
def test_scenario_restart_during_the_image_mark(image, chip, workdir):
    """Task 10.1 (global safety review F1): a restart requested while the selected `otadata` entry is erased and
    not yet written. The `config-delay` hook (15 s) holds the mark between its erase and its write, and the
    restart is requested as soon as the console says so: it says it is held by the mark and lands only after the entry
    was written and read back (`marked valid` before the restart), and the restarted unit's bootloader finds that entry (it does not set up a
    blank `otadata` again) and the image reads it as valid. Before the fix the restart, waiting only for the
    observation, gave up at its bound (2000 ms then) inside the window and cut the mark."""
    def pending(flash: Path) -> None:
        seed_otadata(flash, STATE_PENDING)

    with chain_unit(image, workdir / "restart-mid-mark", prepare=pending) as unit:
        console_from = len(_log(unit))
        # The module's first line is now the published OTA state (m1-ota 3.2); the mark's lines start "image:".
        assert "nova_esp32::validity: image:" not in _log(unit), "the mark ran before the hook was set: nothing tested"
        _post(unit, "/debug/config-delay", f'{{"ms": {MARK_PAUSE_MS}}}'.encode())
        wait_until(lambda: ERASED in _log(unit)[console_from:], timeout_s=120, what="the mark's erase", step_s=0.02)
        banners = _log(unit).count(BANNER)
        assert _post(unit, RESTART, b"{}", auth=True, expect=202) == {}
        _post(unit, "/debug/config-delay", b'{"ms": 0}')  # the observation after the mark is not delayed
        _wait_reboot(unit, banners)
        console = _log(unit)[console_from:]
        erased = console.index(ERASED)
        requested = console.index("restart: answer written or abandoned, restart requested", erased)
        reboot = console.index(BANNER, erased)
        assert requested < reboot, "the restart was requested after the reboot: nothing tested"
        marked = MARKED.search(console, erased)
        assert marked and requested < marked.start() < reboot, "the restart cut the mark"
        held = console.find("restart: held while the image mark rewrites otadata", requested)
        assert 0 <= held < marked.start(), "the restart was not held by the mark"
        assert "image: marking the running slot valid failed" not in console
        settled = re.search(r"restart: configuration (not )?settled[^\n]*", console[marked.start():reboot])
        print(f"restart after the mark: {settled and settled.group(0)}")

        def restarted_reads_valid() -> str | None:
            after = _log(unit)[console_from:][reboot:]
            return after if "image: otadata state Valid, nothing to mark" in after else None

        after = wait_until(restarted_reads_valid, timeout_s=120, what="the restarted unit's otadata read", step_s=1)
        assert "Set actual ota_seq" not in after, "the bootloader found no valid otadata entry after the restart"
        assert MARKED_ANY not in after, "marked again after the restart"


# --- the self-mark of a freshly switched image (m1-ota design D7) ------------------------------------------------

STATE_UNDEFINED, STATE_INVALID = 0xFFFFFFFF, 3
OTA_0, OTA_1, SLOT_SIZE = 0x10000, 0x1F0000, 0x1E0000
INVALIDATED = "image: otadata entry invalidated in place until the healthy mark"
REWRITTEN = "image: otadata entry invalidated by rewriting the entry until the healthy mark"
LAST_FAILED = "image: the last update failed"
LOADED = re.compile(r"boot: Loaded app from partition at offset (0x[0-9a-f]+)")


def _switched_unit(image: Path, workdir: Path, name: str, running_app: Path | None = None,
                   entries: tuple[bytes, bytes] | None = None) -> Path:
    """What an OTA switch to `ota_1` leaves: the previous image in `ota_0` under a `Valid` sequence-1 entry, the
    new one (the same image, or `running_app`'s app) in `ota_1` under a sequence-2 entry that selects it, state
    `Undefined`, in the other sector."""
    flash = copy_with_nvs(image, workdir, name, b"\xFF" * nv.nvs_row()[1])
    data = flash.read_bytes()
    app = data[OTA_0:OTA_0 + SLOT_SIZE] if running_app is None else \
        running_app.read_bytes()[OTA_0:OTA_0 + SLOT_SIZE]
    nv.place(flash, OTA_1, app)
    off, size = _otadata(data)
    first, second = entries or (_entry(1, STATE_VALID), _entry(2, STATE_UNDEFINED))
    nv.place(flash, off, first.ljust(SECTOR, b"\xFF") + second.ljust(SECTOR, b"\xFF"))
    return flash


def _slots_booted(text: str) -> list[str]:
    return LOADED.findall(text)


def test_scenario_new_image_invalidates_itself_and_confirms_after_30_s(image, chip, workdir):
    """Spec "Image rolls itself back": the image the bootloader boots from `ota_1` (entry `Undefined`) writes
    `Invalid` over its state word early in boot (after 15 s the saved `otadata` reads sequence 2 `Invalid`, CRC
    unchanged, one word differs from the seed, the other sector and every other byte untouched), and at 30 s
    `Valid` in place (no erase: the log says so and the rest of the sector stays erased)."""
    flash = _switched_unit(image, workdir, "selfmark")
    off, size = _otadata(flash.read_bytes())
    seed = read_entries(flash.read_bytes())
    text, before = _run(chip, flash, workdir / "selfmark-15.log", "--timeout", "15s")
    assert _slots_booted(text) == ["0x1f0000"], "the new image must be the one booted"
    assert INVALIDATED in text and MARKED_ANY not in text
    after = flash.read_bytes()
    assert read_entries(after)[1] == (2, STATE_INVALID, seed[1][2]), read_entries(after)
    assert read_entries(after)[0] == seed[0]
    nvs_off, nvs_size = nv.nvs_row()
    changed = _changed_outside(before, after, [(nvs_off, nvs_off + nvs_size)])
    assert changed and all(off + SECTOR + 24 <= i < off + SECTOR + 28 for i in changed), \
        f"only the state word may change: {changed[:8]}"
    # 30 s of healthy running from a fresh boot of the invalidated entry? No: that boots the previous image
    # (next test). The confirmation is its own run, from the start.
    flash2 = _switched_unit(image, workdir, "selfmark-45")
    text2, before2 = _run(chip, flash2, workdir / "selfmark-45.log", "--timeout", "45s")
    assert INVALIDATED in text2
    assert re.search(r"image: running slot marked valid after 30 s of healthy running "
                     r"\(otadata Invalid -> Valid, written in place, no erase\)", text2)
    after2 = flash2.read_bytes()
    assert read_entries(after2)[1] == (2, STATE_VALID, seed[1][2])
    assert after2[off + SECTOR + 32:off + 2 * SECTOR] == b"\xFF" * (SECTOR - 32)
    assert not _changed_outside(before2, after2, [(nvs_off, nvs_off + nvs_size)] +
                                [(off + SECTOR + 24, off + SECTOR + 28)]), "more than the state word changed"


def test_scenario_power_cut_in_the_first_30_s_returns_to_the_previous_image(image, chip, workdir):
    """The `otadata` the first run leaves after 15 s (entry `Invalid`) is what a power cut then leaves: the
    bootloader skips it and boots `ota_0`, which says the last update failed, and does not touch `otadata`
    (`Valid` entry of sequence 1 is its own)."""
    flash = _switched_unit(image, workdir, "power-cut")
    _run(chip, flash, workdir / "power-cut-1.log", "--timeout", "15s")
    assert read_entries(flash.read_bytes())[1][1] == STATE_INVALID
    text, before = _run(chip, flash, workdir / "power-cut-2.log", "--timeout", "12s")
    assert _slots_booted(text) == ["0x10000"], "the previous image must boot"
    assert LAST_FAILED in text and INVALIDATED not in text
    off, size = _otadata(before)
    assert flash.read_bytes()[off:off + size] == before[off:off + size], "otadata written by the previous image"


def test_scenario_crash_in_the_first_30_s_returns_to_the_previous_image(image, chip, workdir):
    """A panic 10 s after start (the `fail-boot` image in `ota_1`): the first boot invalidated its entry, the
    reset boots `ota_0` (the base image), and it stays there: one boot of the failing image, no loop."""
    failing = os.environ.get("NOVA_L2_FAIL_BOOT_IMAGE")
    if not failing or not Path(failing).is_file():
        _missing("NOVA_L2_FAIL_BOOT_IMAGE not set (build.sh test esp32s3 --fail-boot 10)")
    flash = _switched_unit(image, workdir, "crash", running_app=Path(failing))
    text, _ = _run(chip, flash, workdir / "crash.log", "--timeout", "50s")
    boots = _slots_booted(text)
    assert boots[0] == "0x1f0000" and len(boots) == 2 and boots[1] == "0x10000", boots
    assert text.count("fail-boot: this image panics on purpose") == 1  # the panic line itself is not flushed
    assert LAST_FAILED in text
    assert read_entries(flash.read_bytes())[1][1] == STATE_INVALID


def test_scenario_access_point_without_its_page(image, chip, workdir):
    """A new image (`ota_1`, built with `force-ap-no-page`: its access point's HTTP connections never start)
    starts its access point on a unit with no stored network: the station's connections listen, on a network that never
    comes, so it is not confirmed, well past the 30 s of the gate, and a restart boots the previous image, which reports
    the failed update. The served access point is `test_scenario_new_image_invalidates_itself_and_confirms_after_30_s`
    (a blank `nvs`: the access point only) and `test_scenario_first_start_after_an_ota_switch` (spec `firmware-update`
    "An image reached by its access point only is confirmed when the page is served")."""
    no_page = os.environ.get("NOVA_L2_NO_AP_PAGE_IMAGE")
    if not no_page or not Path(no_page).is_file():
        _missing("NOVA_L2_NO_AP_PAGE_IMAGE not set (build.sh test esp32s3 -- --features force-ap-no-page)")
    flash = _switched_unit(image, workdir, "no-page", running_app=Path(no_page))
    text, _ = _run(chip, flash, workdir / "no-page-1.log", "--timeout", "90s")
    assert _slots_booted(text) == ["0x1f0000"] and INVALIDATED in text
    # The access point is up with DHCP and DNS; its HTTP connections are the ones this image never starts.
    assert "wifi: access point '" in text and "ap_dhcp: serving" in text
    assert MARKED_ANY not in text, "an image whose access point serves no page was confirmed"
    assert read_entries(flash.read_bytes())[1][1] == STATE_INVALID
    text2, _ = _run(chip, flash, workdir / "no-page-2.log", "--timeout", "12s")
    assert _slots_booted(text2) == ["0x10000"], "the previous image must boot"
    assert LAST_FAILED in text2


def test_scenario_no_previous_image_to_fall_back_to_is_not_invalidated(image, chip, workdir):
    """The entry of the running slot is `Undefined` and the other sector selects the same slot (sequence 1 and 3
    are both `ota_0`): nothing to roll back to, so nothing is written (as before the self-mark); the same when the
    previous slot holds no image header."""
    # Running from ota_0 under seq 3, the other sector seq 1 (also ota_0).
    flash = copy_with_nvs(image, workdir, "no-fallback", b"\xFF" * nv.nvs_row()[1])
    off, size = _otadata(flash.read_bytes())
    nv.place(flash, off, _entry(1, STATE_VALID).ljust(SECTOR, b"\xFF") + _entry(3, STATE_UNDEFINED).ljust(SECTOR, b"\xFF"))
    text, before = _run(chip, flash, workdir / "no-fallback.log", "--timeout", "40s")
    assert INVALIDATED not in text and "otadata state Undefined, nothing to mark" in text
    assert flash.read_bytes()[off:off + size] == before[off:off + size]
    # The previous slot is empty: ota_1 has no image, the entry is not invalidated.
    flash = _switched_unit(image, workdir, "empty-fallback")
    nv.place(flash, OTA_0, b"\xFF" * 16)  # the previous image's header is gone
    off, size = _otadata(flash.read_bytes())
    text, before = _run(chip, flash, workdir / "empty-fallback.log", "--timeout", "15s")
    assert _slots_booted(text) == ["0x1f0000"]
    assert INVALIDATED not in text
    assert flash.read_bytes()[off:off + size] == before[off:off + size]


def test_scenario_new_entry_without_a_rollback_bootloader_is_rewritten_invalid(image, chip, workdir):
    """An entry left `New` (an upstream `/update` built with rollback, under a bootloader that does not turn it
    into `PendingVerify`): `0` cannot become `3` in place, so the image rewrites the entry as `Invalid` (one erase
    and one write; only the state word differs), and the mark at 30 s is the in-place word write: one erase in all.
    A power cut after the rewrite boots the previous image."""
    flash = _switched_unit(image, workdir, "new-entry", entries=(_entry(1, STATE_VALID), _entry(2, STATE_NEW)))
    off, size = _otadata(flash.read_bytes())
    text, before = _run(chip, flash, workdir / "new-entry-15.log", "--timeout", "15s")
    assert _slots_booted(text) == ["0x1f0000"] and REWRITTEN in text and INVALIDATED not in text
    after = flash.read_bytes()
    assert after[off + SECTOR:off + SECTOR + 32] == _entry(2, STATE_INVALID)
    assert after[off + SECTOR + 32:off + 2 * SECTOR] == b"\xFF" * (SECTOR - 32)
    assert after[off:off + SECTOR] == before[off:off + SECTOR], "the other sector was touched"
    text2, _ = _run(chip, flash, workdir / "new-entry-cut.log", "--timeout", "12s")
    assert _slots_booted(text2) == ["0x10000"] and LAST_FAILED in text2
    flash = _switched_unit(image, workdir, "new-entry-45", entries=(_entry(1, STATE_VALID), _entry(2, STATE_NEW)))
    text3, _ = _run(chip, flash, workdir / "new-entry-45.log", "--timeout", "45s")
    assert re.search(r"otadata Invalid -> Valid, written in place, no erase", text3)
    assert flash.read_bytes()[off + SECTOR:off + SECTOR + 32] == _entry(2, STATE_VALID)


def test_scenario_normal_boot_writes_nothing_to_otadata(image, chip, workdir):
    """Spec "Normal boot writes nothing to otadata": the entry of the running slot is already `Valid`, and the
    image runs 45 s (past the mark): `otadata` and the whole flash outside `nvs` are byte-identical, no
    invalidation, no mark."""
    flash = _switched_unit(image, workdir, "normal", entries=(_entry(1, STATE_VALID), _entry(2, STATE_VALID)))
    text, before = _run(chip, flash, workdir / "normal.log", "--timeout", "45s")
    assert _slots_booted(text) == ["0x1f0000"]
    assert INVALIDATED not in text and REWRITTEN not in text and MARKED_ANY not in text
    nvs_off, nvs_size = nv.nvs_row()
    assert not _changed_outside(before, flash.read_bytes(), [(nvs_off, nvs_off + nvs_size)])


# --- an update over storage that was not converted (evolve-nvs-config D5) --------------------------------------

# Every record in its last format before 0x80, on a unit in mode Normal that would charge, written by `nova-nvs` of the
# last revision that reads them (85070004): User v3, Installer v4, System, Credentials, Provisioning and Energy v1,
# Mqtt v5.
OLD_FORMATS = Path(__file__).parent / "fixtures" / "nvs-old-formats.bin"


@pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")
def test_scenario_update_on_a_unit_that_was_not_converted(image, chip, workdir):
    """Specs `firmware-update` "Update on a unit that was not converted" and "Off on a unit that was not converted",
    `config` "Storage that was not converted": the new image finds every record unreadable, so it runs its own access
    point with the default password. It permits no charge, takes no login and no first PIN, applies an Off and reports
    it as not saved, and is not marked. `nvs` keeps every byte, and the next start is the previous slot. That slot
    holds the same image here: what the real previous image reads there is L1 and the transition branch's run."""
    old = OLD_FORMATS.read_bytes()
    offset, size = nv.nvs_row()
    assert len(old) == size
    flash = _switched_unit(image, workdir, "not-converted")
    nv.place(flash, offset, old)
    emu = Emu(chip, flash, workdir / "not-converted.log", ap_password=DEFAULT_AP_PSK, timeout_s=300, control=True)
    console = lambda: emu.log.read_text(errors="replace")  # noqa: E731
    json_type = {"Content-Type": "application/json"}

    def state():
        status, _, doc = http_request_retry(emu.port, "GET", "/api/v1/state", host=AP_ADDRESS)
        return doc if status == 200 else None

    def refused(path: str, body: str) -> str:
        status, _, doc = http_request_retry(emu.port, "POST", path, host=AP_ADDRESS, headers=json_type,
                                            body=body.encode())
        assert status == 409, (path, status, doc)
        return doc["error"]["code"]

    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        shown = wait_until(state, timeout_s=30, what="the first state snapshot")
        assert shown["mode"] == "off" and shown["limits"]["installer_max_ma"] == 0, shown
        assert shown["installer"]["pin_status"] == "recovery_required", shown["installer"]
        assert "storage_read_only" in shown["warnings"], shown["warnings"]
        assert refused("/api/v1/auth/login", f'{{"pin": "{nv.TEST_PIN}"}}') == "recovery_required"
        assert refused("/api/v1/auth/pin", '{"new_pin": "135790"}') == "recovery_required"

        for mode in ("normal", "off"):
            status, _, doc = http_request_retry(emu.port, "POST", "/api/v1/commands/mode", host=AP_ADDRESS,
                                                headers=json_type, body=f'{{"mode": "{mode}"}}'.encode())
            assert status == 200, (mode, status, doc)
        shown = wait_until(lambda: (lambda d: d if d and "settings_not_saved" in d["warnings"] else None)(state()),
                           timeout_s=10, what="the Off reported as not saved")
        assert shown["mode"] == "off" and shown["limits"]["permitted_ma"] == 0, shown

        # Past the 30 s of the mark.
        wait_until(lambda: "image: not marked valid: the storage is read-only or absent" in console(), timeout_s=90,
                   what="the refusal of the mark")
        time.sleep(3)
        assert emu.read_region(offset, size, workdir / "not-converted-after.bin") == old, "nvs changed"

        assert _control(emu.control_port, "reset") == "ok"
        wait_until(lambda: LAST_FAILED in console(), timeout_s=60, what="the previous slot")
    finally:
        text = emu.stop()
    assert _slots_booted(text) == ["0x1f0000", "0x10000"], _slots_booted(text)
    first = text[:text.index(LAST_FAILED)]
    assert INVALIDATED in first and MARKED_ANY not in first
    assert "records of an earlier format only" in first and "storage=read-only" in first
    assert "config: UserStored" not in first
