#!/usr/bin/env python3
"""L2 bootloader probe of change m1-ota, task 3.0 (design D7): what does the bundled bootloader do with an
OTA-installed image?  Manual tool, not part of the pytest suite; L2 evidence only (esp-emu, never hardware).

It copies the merged image of Nova image A (bootloader, table, A in `ota_0`), puts Nova image B (or the
`fail-boot` image) in `ota_1`, and seeds `otadata` with the entry an OTA switch writes: sequence 2 (selects
`ota_1`), state `New`. Then it boots the copy in esp-emu with `--save-state` and prints the bootloader and
firmware lines that answer the three questions, and the `otadata` entries before and after.

  boot      B in ota_1, entry New.  After `--timeout` (default 20 s, before the 30 s mark of design D9):
            (a) did the bootloader boot B?  (b) did it move the entry to PendingVerify?
  rollback  fail-boot image in ota_1, entry New, `--timeout` default 45 s: (c) after the panic, does it
            boot A again from ota_0?

`--state new|undefined|invalid|<word>` is the state of that entry (default `new`; self-mark scheme of m1-ota D7: the switch
writes `undefined`, a booted image writes `invalid` over it in place and `valid` at 30 s, no erase). `--other blank` leaves the other `otadata` sector erased (a unit installed over USB); `--other valid` puts a
Valid sequence-1 entry for `ota_0` there (a unit already switched once).

Build the images first (firmware/esp32/build.sh, see firmware/esp32/README.md "OTA probe"):
  build.sh test esp32s3 --version-suffix a ; build.sh test esp32s3 --version-suffix b
  build.sh test esp32s3 --fail-boot 10 --version-suffix f
Needs esp-emu on PATH. Writes logs and flash copies under tests/l2/artifacts/ota-probe/ (gitignored: the
copies carry no credentials, the `nvs` partition is blank). Never run it against a serial port.
"""
import argparse
import os
import re
import struct
import sys
import zlib
from pathlib import Path

import nvs_support as nv
from nvs_support import SECTOR, boot, copy_with_nvs, place

DIST = nv.REPO / "firmware" / "esp32" / "dist"
SUBTYPE_OTA_DATA, SUBTYPE_OTA_1 = 0x00, 0x11
STATES = {0: "New", 1: "PendingVerify", 2: "Valid", 3: "Invalid", 4: "Aborted", 0xFFFFFFFF: "erased/undefined"}
# Lines worth showing: the ROM and second-stage bootloader, rollback decisions, Nova's banner, resets and marks.
INTERESTING = re.compile(r"(boot:|bootloader|ota|rollback|nova-esp32 \d|reset cause|image:|fail-boot|panic|"
                         r"cores:|rst:|load:|entry 0x)", re.I)


def entry(seq: int, state: int) -> bytes:
    """An `esp_ota_select_entry_t`: sequence, 20 label bytes, state, CRC32 of the sequence alone."""
    return struct.pack("<I20sII", seq, b"\xFF" * 20, state, zlib.crc32(struct.pack("<I", seq), 0xFFFFFFFF))


def table_row(flash: bytes, kind: int, sub: int) -> tuple[int, int]:
    rows = [(off, size) for k, s, off, size, _, _ in nv.read_table_bytes(flash) if (k, s) == (kind, sub)]
    assert len(rows) == 1, f"one partition of type {kind:#x} subtype {sub:#x} expected"
    return rows[0]


def entries(flash: bytes) -> list[str]:
    off, _ = table_row(flash, nv.TYPE_DATA, SUBTYPE_OTA_DATA)
    out = []
    for at in (off, off + SECTOR):
        raw = flash[at:at + 32]
        seq, _label, state, crc = struct.unpack("<I20sII", raw)
        out.append(f"seq={seq:#010x} state={STATES.get(state, hex(state))} crc={crc:#010x}  raw={raw.hex()}")
    return out


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("scenario", choices=["boot", "rollback"])
    ap.add_argument("--other", choices=["blank", "valid"], default="blank")
    ap.add_argument("--state", default="new", help="new|undefined|invalid, or a word such as 0xFFFFFFF3 "
                    "(a torn write of `invalid` over `undefined` leaves a superset of the bits of 3)")
    ap.add_argument("--chip", default="esp32s3")
    ap.add_argument("--dist", type=Path, default=DIST)
    ap.add_argument("--a", default="nova-test-{chip}-a", help="image A (ota_0), name without .bin")
    ap.add_argument("--b", default=None, help="image in ota_1, name without .bin (default per scenario)")
    ap.add_argument("--timeout", default=None, help="esp-emu --timeout (default 20s boot, 45s rollback)")
    args = ap.parse_args()

    chip = args.chip
    b_name = args.b or ("nova-test-{chip}-b" if args.scenario == "boot" else "nova-test-{chip}-fail-boot-f")
    a_merged = args.dist / (args.a.format(chip=chip) + ".merged.bin")
    b_app = args.dist / (b_name.format(chip=chip) + ".bin")
    for path in (a_merged, b_app):
        if not path.is_file():
            sys.exit(f"missing {path}: build it first (see the docstring)")
    timeout = args.timeout or ("20s" if args.scenario == "boot" else "45s")

    work = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "ota-probe"
    work.mkdir(parents=True, exist_ok=True)
    state = {"new": 0, "undefined": 0xFFFFFFFF, "invalid": 3}.get(args.state) or int(args.state, 0)
    name = f"{args.scenario}-{args.other}-{args.state}"
    flash = copy_with_nvs(a_merged, work, name, b"\xFF" * nv.nvs_row()[1])
    raw = flash.read_bytes()
    ota1_off, ota1_size = table_row(raw, 0x00, SUBTYPE_OTA_1)
    otadata_off, otadata_size = table_row(raw, nv.TYPE_DATA, SUBTYPE_OTA_DATA)
    image = b_app.read_bytes()
    assert len(image) <= ota1_size, "image larger than ota_1"
    place(flash, ota1_off, image)
    # The switch writes into the sector that does not hold the active entry: sector 0 when neither is valid.
    if args.other == "valid":  # a unit that ran from ota_0 under a valid sequence-1 entry
        sectors = entry(1, 2).ljust(SECTOR, b"\xFF") + entry(2, state).ljust(SECTOR, b"\xFF")
    else:
        sectors = entry(2, state).ljust(SECTOR, b"\xFF") + b"\xFF" * SECTOR
    place(flash, otadata_off, sectors.ljust(otadata_size, b"\xFF"))

    print(f"A (ota_0): {a_merged.name}\nota_1 @ {ota1_off:#x}: {b_app.name} ({len(image)} B)")
    before = flash.read_bytes()
    print("otadata before:", *entries(before), sep="\n  ")
    log = work / f"{name}.log"
    text = boot(chip, flash, log, "--timeout", timeout, save_state=True, wall_s=300)
    after = flash.read_bytes()
    print("otadata after:", *entries(after), sep="\n  ")
    print(f"--- {log} (selected lines) ---")
    for line in text.splitlines():
        if INTERESTING.search(line):
            print(line[:200])
    changed = [i for i in range(len(before)) if before[i] != after[i]]
    print(f"--- {len(changed)} flash bytes changed; outside otadata and nvs: "
          f"{sum(1 for i in changed if not (otadata_off <= i < otadata_off + otadata_size or nv.nvs_offset() <= i < nv.nvs_offset() + nv.nvs_row()[1]))}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
