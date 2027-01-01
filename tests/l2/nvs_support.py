"""Shared helpers of the L2 storage tests (`test_config_storage.py`, `test_boot_state.py`): `nvs` images in
copies of the merged firmware image, partition tables, and esp-emu runs that save the final flash state.

L2 evidence only: esp-emu, never hardware.
"""
import hashlib
import os
import shutil
import struct
import subprocess
import time
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
PARTITIONS = REPO / "partitions" / "min_spiffs.csv"
# A bench value, never a real PIN.
TEST_PIN = "482913"

SECTOR = 4096
TABLE_OFFSET = 0x8000
TABLE_LEN = 0xC00
_ENTRY = struct.Struct("<HBBII16sI")
_ENTRY_MAGIC = 0x50AA
_MD5_MAGIC = 0xEBEB
TYPE_DATA, SUBTYPE_NVS, SUBTYPE_SPIFFS = 0x01, 0x02, 0x82


def nvs_row() -> tuple[int, int]:
    """(offset, size) of the `nvs` row of partitions/min_spiffs.csv."""
    for line in PARTITIONS.read_text().splitlines():
        cols = [c.strip() for c in line.split(",")]
        if cols and cols[0] == "nvs":
            return int(cols[3], 0), int(cols[4], 0)
    raise AssertionError(f"no nvs row in {PARTITIONS}")


def nvs_offset() -> int:
    return nvs_row()[0]


def nova_nvs_image(workdir: Path, name: str, args: list[str], size: int | None = None,
                   secrets: dict[str, str] | None = None, pin: bool = True) -> Path:
    """`nova-nvs provision` (the firmware's own map code): a Nova `nvs` partition image. `secrets`
    (`ap_psk`, `wifi_psk`) go in through stdin, never on a command line (tools/nova-nvs README). `pin`
    adds the test PIN, i.e. a `credentials` record (a claimed unit)."""
    nvs = workdir / f"{name}.nvs"
    where = ["--size", hex(size)] if size else ["--partition-table", str(PARTITIONS)]
    subprocess.run(
        ["cargo", "run", "-q", "-p", "nova-nvs", "--", "provision", "--out", str(nvs), *where, *args,
         "--secrets", "-"],
        cwd=REPO, check=True, timeout=600,
        input="".join(f"{k}={v}\n" for k, v in {**({"installer_pin": TEST_PIN} if pin else {}), **(secrets or {})}.items()).encode())
    return nvs


def place(flash: Path, offset: int, data: bytes) -> None:
    with flash.open("r+b") as f:
        f.seek(offset)
        f.write(data)


def copy_with_nvs(image: Path, workdir: Path, name: str, nvs: bytes | Path | None) -> Path:
    """A copy of the merged image with `nvs` (an image or its bytes) at the nvs offset of the table."""
    flash = workdir / f"{name}.merged.bin"
    shutil.copyfile(image, flash)
    if nvs is not None:
        place(flash, nvs_offset(), nvs.read_bytes() if isinstance(nvs, Path) else nvs)
    return flash


def boot(chip: str, flash: Path, log: Path, *extra: str, until: tuple[str, ...] = (), save_state: bool = False,
         wall_s: int = 180) -> str:
    """One esp-emu run of `flash`, alone (no relay, no simulator); returns the console text.
    `until` ends the run once every one of these strings stands in a complete line, in any order. esp-emu's own
    `--exit-on` ends it at the first sight of one string, which can cut the line that holds it or leave out a line
    the other core was about to print: use it only when the test reads nothing after that string.
    `save_state` makes esp-emu write the final flash content back over `flash`; such a run ends by itself
    (`--exit-on`, `--timeout`), never by `until`: the flash is read as it was at the string. `wall_s` bounds the
    process (raise it above the `--timeout` of a long run)."""
    assert not (until and save_state), "a saved run ends by --exit-on or --timeout"
    cmd = ["esp-emu", "--chip", chip, "--firmware", str(flash), "--net", "user,net=10.0.2.0/24", *extra]
    if save_state:
        cmd.append("--save-state")
    with log.open("wb") as out:
        emu = subprocess.Popen(cmd, stdout=out, stderr=subprocess.STDOUT,
                               env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})
        try:
            deadline = time.monotonic() + wall_s
            while until and emu.poll() is None and time.monotonic() < deadline:
                complete = log.read_text(errors="replace").rpartition("\n")[0]
                if all(needle in complete for needle in until):
                    emu.terminate()
                    break
                time.sleep(0.1)
            emu.wait(timeout=max(deadline - time.monotonic(), 5))
        finally:
            if emu.poll() is None:
                emu.kill()
                emu.wait()
    return log.read_text(errors="replace")


# ---------------------------------------------------------------------------------------------
# Partition table
# ---------------------------------------------------------------------------------------------

def read_table_bytes(flash: bytes) -> list[tuple[int, int, int, int, bytes, int]]:
    """(type, subtype, offset, size, label, flags) of every entry of the table in a flash image."""
    raw = flash[TABLE_OFFSET:TABLE_OFFSET + TABLE_LEN]
    rows = []
    for at in range(0, TABLE_LEN, _ENTRY.size):
        magic, kind, sub, off, size, label, flags = _ENTRY.unpack_from(raw, at)
        if magic != _ENTRY_MAGIC:
            break
        rows.append((kind, sub, off, size, label, flags))
    return rows


def read_table(flash: Path) -> list[tuple[int, int, int, int, bytes, int]]:
    return read_table_bytes(flash.read_bytes())


def write_table(flash: Path, rows: list[tuple[int, int, int, int, bytes, int]]) -> None:
    """Replace the table of `flash`: the entries, the MD5 entry the bootloader checks, erased bytes after."""
    body = b"".join(_ENTRY.pack(_ENTRY_MAGIC, *row) for row in rows)
    md5 = b"\xEB\xEB" + b"\xFF" * 14 + hashlib.md5(body).digest()
    place(flash, TABLE_OFFSET, (body + md5).ljust(TABLE_LEN, b"\xFF"))


def raw_table(flash: Path) -> bytes:
    with flash.open("rb") as f:
        f.seek(TABLE_OFFSET)
        return f.read(TABLE_LEN)


# ---------------------------------------------------------------------------------------------
# Upstream ESP-IDF NVS fixture (the firmware this one replaces)
# ---------------------------------------------------------------------------------------------

def esp_crc32(data: bytes) -> int:
    """ESP-IDF's NVS CRC, from its definition (reflected polynomial, zero register, complemented):
    the oracle of crates/config/tests/nvs_classify.rs."""
    reg = 0
    for byte in data:
        for bit in range(8):
            top = (reg ^ (byte >> bit)) & 1
            reg >>= 1
            if top:
                reg ^= 0xEDB88320
    return ~reg & 0xFFFFFFFF


# Header of the first page of an image generated by ESP-IDF v5.5's nvs_partition_gen (same golden value
# as crates/config/tests/nvs_classify.rs).
GOLDEN_HEADER = bytes.fromhex("feffffff00000000feffffffffffffffffffffffffffffffffffffff842dbab9")
_PAGE_ACTIVE, _PAGE_FULL = 0xFFFFFFFE, 0xFFFFFFFC


def _page(state: int, seq: int, items: list[tuple[int, int, bytes, bytes]]) -> bytes:
    """One upstream v2 page: header, entry-state bitmap, then written 32-byte items
    `(namespace index, type, key, 8 data bytes)`."""
    page = bytearray(b"\xFF" * SECTOR)
    page[0:4] = struct.pack("<I", state)
    page[4:8] = struct.pack("<I", seq)
    page[8] = 0xFE
    page[28:32] = struct.pack("<I", esp_crc32(bytes(page[4:28])))
    bitmap = 0xFFFFFFFFFFFFFFFF
    for i, (ns, kind, key, data) in enumerate(items):
        item = bytearray(32)
        item[0], item[1], item[2], item[3] = ns, kind, 1, 0xFF
        item[8:24] = key.ljust(16, b"\0")
        item[24:32] = data.ljust(8, b"\xFF")
        item[4:8] = struct.pack("<I", esp_crc32(bytes(item[0:4]) + bytes(item[8:32])))
        page[64 + 32 * i:64 + 32 * (i + 1)] = item
        bitmap &= ~(1 << (2 * i))  # state 0b10: written
    page[32:64] = struct.pack("<Q", bitmap) + b"\xFF" * 24
    return bytes(page)


def upstream_nvs(size: int) -> bytes:
    """An upstream NVS partition of `size` bytes: a full page, an active one, the rest erased.
    Every written sector carries a valid ESP-IDF page header (spec `config-storage`, first boot rule)."""
    first = _page(_PAGE_FULL, 0, [(0, 1, b"openevse", b"\x01"), (1, 1, b"opmode", b"\x03")])
    second = _page(_PAGE_ACTIVE, 1, [(1, 1, b"divert", b"\x01")])
    return (first + second).ljust(size, b"\xFF")


def has_upstream_header(sector: bytes) -> bool:
    return len(sector) == SECTOR and sector[28:32] == struct.pack("<I", esp_crc32(sector[4:28])) \
        and sector[0:4] in (struct.pack("<I", s) for s in (0xFFFFFFFF, _PAGE_ACTIVE, _PAGE_FULL, 0xFFFFFFF8))


def sectors(data: bytes) -> list[bytes]:
    return [data[i:i + SECTOR] for i in range(0, len(data), SECTOR)]


def damage_last_item(nvs: bytes) -> bytes:
    """`nvs` with one bit flipped in the newest item of its first page: that record reads unreadable, and the map
    stays writable."""
    page = bytearray(nvs)
    last = max(i for i in range(SECTOR) if page[i] != 0xFF)
    page[last - 8] ^= 0x01
    return bytes(page)
