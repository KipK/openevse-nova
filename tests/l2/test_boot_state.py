"""L2: what the firmware/esp32 boot does with the `nvs` partition it finds (change m1-firmware-integration,
task 2.6, spec `config-storage`, design D7, D8): blank, upstream ESP-IDF data, corrupted Nova data, a
partition table without `nvs` and one with `nvs` moved.

Each test copies the merged image of NOVA_L2_IMAGE, puts bytes at the `nvs` offset (and, for the last two
scenarios, a rewritten partition table), and boots it in esp-emu alone with `--save-state`: esp-emu then
writes the final flash content back over the copy, so the partition bytes are compared before and after
(design D15, no read-back hook). The bootloader rewrites `otadata` on the first boot of an image, so that
partition is excluded from the comparison; every other byte outside the `nvs` partition must not change.

Switched on by NOVA_L2_CONFIG=1 (ci-run.sh sets it for `nova` images). L2 evidence only, nothing here is
hardware-verified. On the esp32 `emu` image esp-emu blocks core 0 in the Wi-Fi setup, so the `config` task
never runs there: the boot-time checks run on both chips, the run-time ones (a refused write) on esp32s3.
"""
import os
import re
import shutil
from pathlib import Path

import pytest

import nvs_support as nv
from nvs_support import SECTOR, boot, copy_with_nvs, nova_nvs_image

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_CONFIG") != "1", reason="NOVA_L2_CONFIG not set")

CONTROL_STARTED = "nova_esp32::heap: HEAP control-started"
BLANK = b"\xFF" * SECTOR
# A fresh unit: no record at all, not commissioned, unclaimed (spec "First boot after switching from upstream").
FRESH = re.compile(r"config: commissioned=false installer_max_ma=0 pin=Unclaimed mode=\w+ storage=writable")
# Every record unreadable: the installer gate closed, installer access "recovery required", no claim.
UNREADABLE = re.compile(r"config: commissioned=true installer_max_ma=0 pin=RecoveryRequired mode=Off "
                        r"storage=read-only")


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
    return os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "boot-state"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _only_run_time_on_s3(chip: str) -> None:
    if chip == "esp32":
        pytest.skip("esp32 emu image: esp-emu blocks core 0 in the Wi-Fi setup, so the config task never runs")


def _boot_saving(chip: str, flash: Path, log: Path, *extra: str) -> tuple[str, bytes]:
    """Boot `flash` with `--save-state`; returns the console text and the flash content before the run."""
    before = flash.read_bytes()
    text = boot(chip, flash, log, "--timeout", "30s", *extra, save_state=True)
    return text, before


def _assert_unchanged_outside(before: bytes, after: bytes, *, allowed: list[tuple[int, int]]) -> None:
    """Every byte of the flash is as before, except `otadata` (the bootloader's) and the `allowed` ranges."""
    assert len(before) == len(after), "flash size changed"
    skip = [(off, off + size) for kind, sub, off, size, _, _ in nv.read_table_bytes(before) if (kind, sub) == (1, 0)]
    skip += [(off, off + size) for off, size in allowed]
    changed = [i for i in range(len(before)) if before[i] != after[i] and not any(a <= i < b for a, b in skip)]
    assert not changed, f"{len(changed)} bytes changed outside {skip}, first at {changed[0]:#x}"


def _nvs_bytes(flash: Path | bytes) -> bytes:
    data = flash if isinstance(flash, bytes) else flash.read_bytes()
    off, size = nv.nvs_row()
    return data[off:off + size]


def _line_index(text: str, needle: str) -> int:
    assert needle in text, f"{needle!r} not in the log"
    return text.index(needle)


# --- blank ------------------------------------------------------------------------------------------------

def test_scenario_blank_nvs_boots_as_a_fresh_unit(image, chip, workdir):
    """A blank `nvs` needs no erase: the unit boots fresh and the format path is not taken."""
    flash = copy_with_nvs(image, workdir, "blank", b"\xFF" * nv.nvs_row()[1])
    text, _ = _boot_saving(chip, flash, workdir / "blank.log", "--exit-on", CONTROL_STARTED)
    assert "nvs: blank at " in text
    assert FRESH.search(text), "not a fresh unit"
    assert "formatting" not in text and "format failed" not in text


# --- first boot after switching from upstream --------------------------------------------------------------

def test_scenario_first_boot_after_switching_from_upstream(image, chip, workdir):
    """An upstream ESP-IDF NVS fixture (valid page headers) is formatted before core 1 starts, the unit boots
    fresh, and the formatted partition boots again without a second format."""
    fixture = nv.upstream_nvs(nv.nvs_row()[1])
    assert any(nv.has_upstream_header(s) for s in nv.sectors(fixture)), "the fixture has no upstream page"
    flash = copy_with_nvs(image, workdir, "upstream", fixture)
    text, before = _boot_saving(chip, flash, workdir / "upstream-boot1.log", "--exit-on", CONTROL_STARTED)
    assert _line_index(text, "nvs: upstream ESP-IDF NVS at 0x9000, formatting") < _line_index(text, CONTROL_STARTED), \
        "the format must run before core 1 starts"
    assert FRESH.search(text), "not a fresh unit after the format"
    after = flash.read_bytes()
    assert _nvs_bytes(before) == fixture
    assert not any(nv.has_upstream_header(s) for s in nv.sectors(_nvs_bytes(after))), "upstream pages remain"
    off, size = nv.nvs_row()
    _assert_unchanged_outside(before, after, allowed=[(off, size)])

    second = boot(chip, flash, workdir / "upstream-boot2.log", "--timeout", "30s", "--exit-on", CONTROL_STARTED)
    assert FRESH.search(second) and "formatting" not in second, "the second boot formatted again"


def test_scenario_format_cut_short(image, chip, workdir):
    """What a format cut short leaves (erased sectors, one half-erased sector, then upstream pages) is
    formatted again."""
    size = nv.nvs_row()[1]
    half_erased = bytes([0xFE, 0xFF, 0xFF, 0xFF]) + b"\x00\x13" + b"\xFF" * (SECTOR - 6)  # no valid header
    upstream = nv.upstream_nvs(size)
    assert not nv.has_upstream_header(half_erased)
    fixture = BLANK + half_erased + upstream[:SECTOR] + BLANK * (size // SECTOR - 3)
    flash = copy_with_nvs(image, workdir, "format-cut", fixture)
    text, before = _boot_saving(chip, flash, workdir / "format-cut.log", "--exit-on", CONTROL_STARTED)
    assert _line_index(text, "nvs: an upstream format cut short at 0x9000, formatting again") \
        < _line_index(text, CONTROL_STARTED)
    assert FRESH.search(text)
    assert _nvs_bytes(flash) == b"\xFF" * size


# --- corrupted Nova storage --------------------------------------------------------------------------------

def _corrupted_image(image: Path, workdir: Path, name: str) -> Path:
    """A commissioned `nova-nvs` image (installer 16000, user Off, credentials) with one byte written in a
    page that must be blank: the map reports corruption (nvs-map `an_open_page_that_is_not_blank_latches`)."""
    good = nova_nvs_image(workdir, name, ["--installer-max-ma", "16000", "--phases", "1", "--user-off"]).read_bytes()
    damaged = bytearray(good)
    assert damaged[3 * SECTOR + 100] == 0xFF
    damaged[3 * SECTOR + 100] = 0x7F
    return copy_with_nvs(image, workdir, name, bytes(damaged))


def test_scenario_corrupted_nova_storage(image, chip, workdir):
    """Nova's own storage that cannot be read and is not upstream data: nothing is written or erased, the
    installer gate is closed, installer access reports recovery required, no claim is possible."""
    flash = _corrupted_image(image, workdir, "corrupted")
    text, before = _boot_saving(chip, flash, workdir / "corrupted.log", "--exit-on", CONTROL_STARTED)
    assert "nvs: Nova map (or damage) at 0x9000" in text, "the classifier must not call this upstream or blank"
    assert "nvs: storage corrupted" in text
    assert UNREADABLE.search(text), "installer gate / PIN status of a corrupted unit"
    for key in ("User", "Installer", "System", "Credentials", "Provisioning"):
        assert re.search(rf"config: {key} Unreadable", text), f"{key} record must read as unreadable"
    assert "formatting" not in text and "format failed" not in text
    after = flash.read_bytes()
    assert _nvs_bytes(after) == _nvs_bytes(before), "the nvs partition changed"
    _assert_unchanged_outside(before, after, allowed=[])


def test_scenario_unknown_nvs_data_is_never_formatted(image, chip, workdir):
    """Two sectors of pages that carry neither an ESP-IDF header nor a Nova page marker: left alone."""
    size = nv.nvs_row()[1]
    unknown = bytes([0xFE, 0xFF, 0xFF, 0xFF]) + b"\x00\x13" + b"\xFF" * (SECTOR - 6)
    flash = copy_with_nvs(image, workdir, "unknown", unknown * 2 + BLANK * (size // SECTOR - 2))
    text, before = _boot_saving(chip, flash, workdir / "unknown.log", "--exit-on", CONTROL_STARTED)
    assert "formatting" not in text and "format failed" not in text
    assert UNREADABLE.search(text)
    assert _nvs_bytes(flash) == _nvs_bytes(before)
    _assert_unchanged_outside(before, flash.read_bytes(), allowed=[])


def test_scenario_commands_on_corrupted_storage(image, chip, workdir):
    """What a command on a corrupted unit does, as far as L2 reaches before the HTTP API (group 5): the
    boot-time Off (m1-config D4: a unit without a readable user record boots Off and stages that record) is
    applied, its write is refused without a flash access and reported failed (`UserFailed`, the manager
    retries), and the partition bytes are unchanged.

    Not covered here, left to group 5: the PUT /system and mode commands over HTTP and the
    `settings_not_saved` warning in the API. The access point with the default password on this image is
    `test_network.py::test_scenario_access_point_on_corrupted_storage`."""
    _only_run_time_on_s3(chip)
    flash = _corrupted_image(image, workdir, "commands")
    text, before = _boot_saving(chip, flash, workdir / "commands.log", "--exit-on", "config: UserFailed")
    assert "mode=Off" in text and "storage=read-only" in text, "mode Off applies on a read-only unit"
    assert "config: task running, storage read-only" in text
    assert re.search(r"nvs: read-only, Write \{ key: User, len: \d+ \} refused: settings not saved until reboot", text)
    assert "config: UserStored" not in text, "a write was reported stored on a corrupted unit"
    assert "config: UserFailed" in text
    after = flash.read_bytes()
    assert _nvs_bytes(after) == _nvs_bytes(before)
    _assert_unchanged_outside(before, after, allowed=[])


# --- partition tables --------------------------------------------------------------------------------------

def _table_without_nvs(flash: Path) -> None:
    nv.write_table(flash, [row for row in nv.read_table(flash) if (row[0], row[1]) != (nv.TYPE_DATA, nv.SUBTYPE_NVS)])


def test_scenario_no_nvs_partition(image, chip, workdir):
    """A partition table without `nvs`: every record is unreadable (gate closed, recovery required), and
    nothing is written anywhere, in particular not where `nvs` used to be."""
    decoy = nova_nvs_image(workdir, "no-nvs", ["--installer-max-ma", "16000", "--phases", "1", "--user-off"])
    flash = copy_with_nvs(image, workdir, "no-nvs", decoy)
    _table_without_nvs(flash)
    assert all(row[1] != nv.SUBTYPE_NVS for row in nv.read_table(flash))
    exit_on = CONTROL_STARTED if chip == "esp32" else "config: UserFailed"
    text, before = _boot_saving(chip, flash, workdir / "no-nvs.log", "--exit-on", exit_on)
    assert "nvs: no usable nvs partition (Missing)" in text
    assert UNREADABLE.search(text), "every record must be unreadable"
    assert "installer_max_ma=16000" not in text, "the decoy at the old offset was read"
    after = flash.read_bytes()
    off, size = nv.nvs_row()
    assert after[off:off + size] == decoy.read_bytes(), "the old nvs area was written"
    _assert_unchanged_outside(before, after, allowed=[])
    if chip == "esp32s3":
        assert "config: task running, storage absent" in text


def test_scenario_repartitioned_unit(image, chip, workdir):
    """`nvs` moved (0x3D0000, where `spiffs` was): Nova reads its records there, not at 0x9000, and on
    esp32s3 also writes there (the user record missing from the image is stored at run time)."""
    new_off, size = 0x3D0000, 0x5000
    args = ["--installer-max-ma", "16000", "--phases", "1"]
    mine = nova_nvs_image(workdir, "moved-mine", args, size=size)
    decoy = nova_nvs_image(workdir, "moved-decoy", ["--installer-max-ma", "10000", "--phases", "1", "--user-off"],
                           size=size)
    flash = copy_with_nvs(image, workdir, "moved", decoy)  # at the old offset 0x9000
    nv.place(flash, new_off, mine.read_bytes())
    rows = []
    for kind, sub, off, sz, label, flags in nv.read_table(flash):
        if (kind, sub) == (nv.TYPE_DATA, nv.SUBTYPE_NVS):
            off = new_off
        elif (kind, sub) == (nv.TYPE_DATA, nv.SUBTYPE_SPIFFS):
            off, sz = new_off + size, sz - size
        rows.append((kind, sub, off, sz, label, flags))
    nv.write_table(flash, rows)
    old_off = nv.nvs_row()[0]
    exit_on = CONTROL_STARTED if chip == "esp32" else "config: UserStored"
    text, before = _boot_saving(chip, flash, workdir / "moved.log", "--exit-on", exit_on)
    assert "nvs: Nova map (or damage) at 0x3d0000" in text
    assert "config: commissioned=true installer_max_ma=16000" in text, "records of the new offset not loaded"
    assert "installer_max_ma=10000" not in text, "the old offset was read"
    after = flash.read_bytes()
    assert after[old_off:old_off + size] == decoy.read_bytes(), "the old offset was written"
    allowed = []
    if chip == "esp32s3":
        assert "config: task running, storage writable" in text
        assert "config: UserStored" in text
        assert after[new_off:new_off + size] != mine.read_bytes(), "the store did not reach the new offset"
        allowed = [(new_off, size)]
    else:
        assert after[new_off:new_off + size] == mine.read_bytes()
    _assert_unchanged_outside(before, after, allowed=allowed)
