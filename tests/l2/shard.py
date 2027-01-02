#!/usr/bin/env python3
"""Split the L2 suite into N shards of about the same duration, one runner each (nightly.yml).

Usage: tests/l2/shard.py <i>/<n>    prints the test files of shard i (1-based), one per line

A test file is never split: its tests share one unit and depend on their order. Every `test_*.py` of this directory lands
in exactly one shard, a file missing from SECONDS too (it counts for DEFAULT_S), so a new file always runs in the nightly.
"""
import sys
from pathlib import Path

DEFAULT_S = 120
# Seconds on a GitHub runner (run 51042380680, 2026-12-22), only used to balance the shards. Each shard writes its real
# figures to `artifacts/junit.xml`: update the table when one shard takes much longer than the others.
SECONDS = {
    "test_shedding": 2970,  # measured on a developer host, 2026-12-31
    "test_solar": 1310,  # estimate, 2027-01-01: 1600 measured, less two start/pause cycles
    "test_session_limit": 875,  # measured on a developer host, 2026-12-24: its limits count in real time
    "test_schedule": 1600,  # estimate, 2027-01-01: its slots count in real time
    "test_vehicle_wake": 1100,  # estimate, six boots and real-time waits for the vehicle
    "test_vehicle": 300,  # measured on a developer host, 2026-12-26
    "test_session_history": 390,  # measured on a developer host, 2026-12-28
    "test_manual_start": 950,  # measured on a developer host, 2026-12-31: seven units, minimum off times in real time
    "test_rfid": 300,  # measured on a developer host, 2026-12-28: minimum off times count in real time
    "test_rfid_admin": 300, "test_rfid_remote": 250, "test_rfid_faults": 700, "test_rfid_load": 300, "test_rfid_ota": 250,
    "test_tls_client": 390, "test_tls_timing": 490, "test_tls_series": 220,  # measured on a developer host, 2026-12-31
    # measured on a developer host, 2027-01-01
    "test_download": 300, "test_download_restart": 360, "test_download_hold": 440, "test_download_site": 435,
    "test_download_network": 600, "test_download_timing": 720, "test_languages": 450, "test_languages_off": 260,  # measured on a developer host, 2027-01-02
    "test_restart_without_button": 250,  # measured on a developer host, 2026-12-27
    # measured on a developer host, 2026-12-27: restarts 60 s apart and the 30 s minimum off time count in real time
    "test_controller_faults": 370, "test_controller_restart": 200, "test_controller_settings": 160,
    # estimate, 2027-01-01 (1428 measured, less 100 s): the ages of the readings count in real time
    "test_http_inputs": 1330, "test_http_inputs_load": 330, "test_vehicle_http": 140, "test_input_token": 45,
    "test_board_button": 600,  # 2026-12-30: one unit per test, the presses count in real time
    "test_ota_timing": 2210, "test_ota_hold": 1010, "test_ota_handover": 790, "test_mqtt": 680, "test_image_validity": 690,
    "test_ota_hooks": 620, "test_ota_rollback": 600, "test_ota_refusals": 460, "test_stream_heap": 410,
    "test_wifi_scan": 370, "test_network": 350, "test_energy_meter": 330, "test_console_chain": 300, "test_scenarios": 290,
    "test_ota": 290, "test_ota_open_page": 220, "test_mqtt_commands": 330, "test_mqtt_discovery": 280, "test_mqtt_certificate": 230, "test_mqtt_tls": 200, "test_mqtt_state": 240, "test_console_load": 220, "test_sntp": 200, "test_hooks": 180, "test_reset": 230,
    "test_http": 50, "test_ap_password": 50, "test_console_secrets": 40, "test_wifi_join_ap": 40, "test_smoke_chain": 40,
    "test_led": 115,  # measured on a developer host, 2026-12-28
    "test_display": 300,  # measured on a developer host, 2027-01-02
    "test_commands": 30, "test_captive": 30, "test_auth": 20, "test_console": 10, "test_assets": 10, "test_installer": 10,
    "test_events_chain": 10, "test_api_routes": 80, "test_config_storage": 10, "test_boot_state": 5,
    "test_isolation": 0, "test_mqtt_flood": 0, "test_pause_flood": 0,  # manual soaks, skipped in CI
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
