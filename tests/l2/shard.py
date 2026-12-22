#!/usr/bin/env python3
"""Split the L2 suite into N shards of about the same duration, one runner each (nightly.yml).

Usage: tests/l2/shard.py <i>/<n>    prints the test files of shard i (1-based), one per line

A test file is never split: its tests share one unit and depend on their order. Every `test_*.py` of this directory lands
in exactly one shard, a file missing from SECONDS too (it counts for DEFAULT_S), so a new file always runs in the nightly.
"""
import sys
from pathlib import Path

DEFAULT_S = 300
# Rough seconds on a GitHub runner, only used to balance the shards. Each shard writes its real figures to
# `artifacts/junit.xml`: update the table when one shard takes much longer than the others.
SECONDS = {
    "test_ota_timing": 1700, "test_ota_handover": 1080, "test_ota_hold": 900, "test_ota_hooks": 900,
    "test_ota_rollback": 600, "test_ota_refusals": 480, "test_ota": 360,
    "test_mqtt": 720, "test_mqtt_yield": 360, "test_network": 240, "test_image_validity": 240,
    "test_reset": 480, "test_console_chain": 300, "test_flash_churn": 300, "test_smoke_chain": 300,
    "test_isolation": 5, "test_mqtt_flood": 5, "test_pause_flood": 5,  # manual soaks, skipped in CI
    "test_ap_password": 30, "test_assets": 30, "test_config_storage": 30, "test_events_chain": 60,
    "test_auth": 60, "test_console_secrets": 60, "test_setup_restart": 60, "test_captive": 120, "test_http": 120,
}


def shards(files: list[str], count: int) -> list[list[str]]:
    """Longest file first, each into the shard with the least work so far."""
    loads = [0] * count
    out: list[list[str]] = [[] for _ in range(count)]
    for name in sorted(files, key=lambda f: (-SECONDS.get(Path(f).stem, DEFAULT_S), f)):
        i = loads.index(min(loads))
        loads[i] += SECONDS.get(Path(name).stem, DEFAULT_S)
        out[i].append(name)
    return [sorted(s) for s in out]


def main() -> None:
    index, count = (int(x) for x in sys.argv[1].split("/"))
    if not 1 <= index <= count:
        sys.exit(f"shard {index}/{count}: out of range")
    files = [p.name for p in Path(__file__).parent.glob("test_*.py")]
    print("\n".join(shards(files, count)[index - 1]))


if __name__ == "__main__":
    main()
