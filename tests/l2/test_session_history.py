"""L2: the session history on the full chain (change `m4-session-history`, task 3.1; spec `session-history`, design D3 to
D5), on `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator
simulator). The units are three-phase at 80 A (55 kW), so a session of 100 Wh takes 7 s; the limit of the image is not
changed. Two units:

- an aged map (`nova-nvs --aged-for-energy`: the next energy store collects garbage and lasts most of a second), for the
  Off sent during the meter store that makes a row due;
- one unit for everything else, in file order, with the local time server (`sntp_server.py`) and random bytes in the
  first three sectors of the data partition, as a file system of the upstream firmware would leave.

The oracles are `GET /api/v1/history` and `GET /api/v1/state`, the console lines `history: ...`, `restart: ...` and
`config: ...`, and the flash read back (esp-emu `read-region`). The `history-hold` hook holds a step of the history
(the erase of a sector or the write of a row) so that a restart can be asked while it runs.

L2 evidence only: esp-emu, a simulated controller and vehicle, nothing here is hardware (task 4.1). Needs
NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1 and NOVA_L2_SNTP=1 (ci-run.sh sets all four for `nova`), esp32s3
only, and for the update NOVA_L2_OTA_B (the `test` image built with `--version-suffix b`). Logs in
`artifacts/session-history/`.
"""
import json
import os
import random
import re
import types
import urllib.request
from pathlib import Path

import pytest

from console_support import api, emu_log, login, sim, stats, try_state, wait_kind
from nvs_support import SECTOR, SUBTYPE_SPIFFS, nova_nvs_image, nvs_offset, read_table
from sntp_server import SntpServer
from test_energy_meter import FLUSH, SETTLED
from test_flash_churn import USER_STORED, stores
from test_http import wait_until
from test_ota import curl_upload
from test_reset import (BANNER, CHARGE_WAIT_S, CONFIRMED, FRESH, REBOOT_WAIT_S, RESET, RESTART, _missing, chain_unit)
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_SNTP") != "1", reason="NOVA_L2_SNTP not set"),
]

GATEWAY = "10.0.2.1"
SNTP_PORT = int(os.environ.get("NOVA_L2_SNTP_PORT", "12123"))
AMPS, PHASES = 80, 3
UNIT = {"limit_ma": AMPS * 1000, "phases": PHASES}
# A session under 100 Wh is made at 10 A (6.9 kW, 2 Wh a second): it cannot pass the minimum while the test stops it.
SMALL_AMPS = 10
HISTORY = "/api/v1/history"
ERASED = "history: sector erased for the next sessions"
STORED = "history: session stored"
HELD = "hooks: history Store"
REQUESTED = "restart: answer written or abandoned, restart requested"
ENERGY_STORE = "config: store Energy begins"
# Seconds that a date may be off the guest's UTC read around the plug-in (`_utc`).
DATE_SLACK_S = 5
SYNCED = re.compile(r"^\s*(\d+) +INFO +\S+: sntp: sample accepted, unix (\d+) s", re.M)
UNLOCKED = re.compile(r"^\s*(\d+) +INFO +rapi: \d+ TX \$SB", re.M)
# A meter save can wait 60 s after the one before (`ENERGY_CLOSE_SAVE_MIN_SPACING_MS`), in guest time.
SAVE_WAIT_S = 150


def _image() -> Path:
    return Path(os.environ.get("NOVA_L2_IMAGE", ""))


def _artifacts(name: str) -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "session-history" / name


# ---- helpers -------------------------------------------------------------------------------------------------------

def _history(unit) -> list[tuple[int | None, int, int]]:
    """(plug-in date, charging s, Wh) of each listed session, newest first."""
    status, doc = api(unit, "GET", HISTORY)
    assert status == 200, (status, doc)
    columns = [doc["started_at_s"], doc["charge_time_s"], doc["energy_wh"]]
    assert len({len(c) for c in columns}) == 1, doc
    return list(zip(*columns))


def _energy(unit) -> dict:
    state = try_state(unit)
    assert state is not None, "the unit did not answer GET state"
    return state["energy"]


def _ev_rate(unit, amps: int) -> None:
    req = urllib.request.Request(f"http://127.0.0.1:{unit['sim_http']}/api/ev/max_rate", method="POST",
                                 data=json.dumps({"amps": amps}).encode(), headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        assert r.status == 200, r.status


def _synced(unit) -> tuple[str, int, int]:
    """(console of the running boot, guest ms of its last SNTP sample, the UTC second of that sample)."""
    def sample() -> tuple[str, int, int] | None:
        console = emu_log(unit)
        console = console[console.rfind(BANNER):]
        found = SYNCED.findall(console)
        return (console, int(found[-1][0]), int(found[-1][1])) if found else None

    return wait_until(sample, timeout_s=60, what="the clock set", step_s=0.5)


def _utc(unit) -> float:
    """The unit's UTC time now: its last SNTP sample and its uptime, so the emulator's speed does not matter."""
    _, at_ms, unix_s = _synced(unit)
    return unix_s + (stats(unit)["uptime_ms"] - at_ms) / 1000


def _plug(unit) -> float:
    """The vehicle is plugged in and asks for charge; the unit's UTC time just before."""
    at = _utc(unit)
    sim(unit, "/api/ev/connect")
    sim(unit, "/api/ev/request_charge")
    return at


def _wait_wh(unit, wh: int) -> dict:
    return wait_until(lambda: (e := _energy(unit))["session_open"] and e["session_wh"] >= wh and e,
                      timeout_s=CHARGE_WAIT_S, what=f"a session of {wh} Wh", step_s=0.5)


def _stop_charge(unit) -> dict:
    """The vehicle stops asking; the open session once its figures stand still."""
    sim(unit, "/api/ev/stop_charge")
    wait_kind(unit, "connected", 60, "the vehicle connected, not charging")
    last: list = [None]

    def standing() -> dict | None:
        energy = _energy(unit)
        same, last[0] = energy == last[0], energy
        return energy if same else None

    return wait_until(standing, timeout_s=60, what="the session's figures standing still", step_s=1.5)


def _unplug(unit) -> None:
    sim(unit, "/api/ev/disconnect")
    wait_until(lambda: not _energy(unit)["session_open"], timeout_s=30, what="the session closed", step_s=0.05)


def _wait_line(unit, line: str, start: int, timeout_s: float = SAVE_WAIT_S) -> None:
    wait_until(lambda: line in emu_log(unit)[start:], timeout_s=timeout_s, what=f"`{line}`", step_s=0.02)


def _hook(unit, path: str, ms: int) -> None:
    status, doc = api(unit, "POST", path, {"ms": ms})
    assert status == 200, (status, doc)


def _wait_guest_ms(unit, ms: int) -> None:
    until = stats(unit)["uptime_ms"] + ms
    wait_until(lambda: stats(unit)["uptime_ms"] >= until, timeout_s=ms / 1000 + 60, what=f"{ms} ms of guest time",
               step_s=0.5)


def _wait_up(unit, banners: int, start: int) -> str:
    """The console from `start` once the restarted unit has its link up again."""
    wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=REBOOT_WAIT_S, what="the chip to restart",
               step_s=0.5)
    wait_until(lambda: "Link(Up)" in emu_log(unit)[start:].rsplit(BANNER, 1)[-1] and try_state(unit),
               timeout_s=REBOOT_WAIT_S, what="the link up after the restart", step_s=0.5)
    return emu_log(unit)[start:]


def _restart(unit) -> str:
    """An installer restart; the console of the run that ends, from the request on."""
    banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    console = _wait_up(unit, banners, start)
    old = console[:console.find(BANNER)]
    assert SETTLED in old, "the restart did not settle within its bound:\n" + old[-1500:]
    return old


def _in_order(console: str, *lines: str) -> None:
    at = 0
    for line in lines:
        found = console.find(line, at)
        assert found >= 0, f"`{line}` not after offset {at} of:\n{console[-3000:]}"
        at = found + len(line)


def _dated(row: tuple, at: float) -> None:
    assert row[0] is not None, f"no date: {row}"
    assert abs(row[0] - at) <= DATE_SLACK_S, (row, at)


def _spiffs(flash: Path) -> int:
    return next(off for _, sub, off, *_ in read_table(flash) if sub == SUBTYPE_SPIFFS)


def _sectors(unit, count: int) -> list[bytes]:
    """The first `count` sectors of the data partition, as the running machine holds them."""
    out = unit["workdir"] / "spiffs.bin"
    offset = _spiffs(unit["workdir"] / "commissioned.merged.bin")
    assert _control(unit["emu_ctl"], f"read-region {offset:#x} {count * SECTOR:#x} {out}") == "ok", "read-region"
    data = out.read_bytes()
    return [data[i * SECTOR:(i + 1) * SECTOR] for i in range(count)]


# ---- an Off during the meter store that makes a row due ------------------------------------------------------------

def test_scenario_off_during_the_meter_store_goes_before_the_row():
    """Spec `session-history` "Off while sessions wait" and design D4 (commit 1ffdbf2c). The close save of the session
    is the first energy store of an aged map, so it collects garbage and lasts most of a second. Mode Off is sent once
    the store has begun, and is applied while it runs (the guest's uptime after the answer is before the store's end).
    `config: UserStored` comes before the first step of the history: without the return of `config_task::write_due` on a
    new snapshot, the erase of the sector would go first."""
    with chain_unit(_image(), _artifacts("off-during-store"), emu_timeout="900s", nvs_args=("--aged-for-energy",),
                    secrets={"ap_psk": "aged-ap-psk-1"}, **UNIT) as unit:
        _ev_rate(unit, AMPS)
        _wait_wh(unit, 110)
        _stop_charge(unit)
        start = len(emu_log(unit))
        sim(unit, "/api/ev/disconnect")
        _wait_line(unit, ENERGY_STORE, start)
        status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})
        assert status == 200, (status, doc)
        applied_by = stats(unit)["uptime_ms"]
        _wait_line(unit, STORED, start)
        console = emu_log(unit)[start:]
        rows = _history(unit)
    energy = [s for s in stores(console) if s["key"] == "Energy"]
    assert energy and energy[0]["ok"] and energy[0]["erases"] == 1, f"no collecting energy store: {energy}"
    assert applied_by < energy[0]["t1"], f"the Off came after the store ({applied_by} ms, {energy[0]}): nothing tested"
    begun = console.find(ENERGY_STORE)
    off = USER_STORED.search(console, begun)
    assert off, "the Off was not stored"
    first_step = console.find("history: ", begun)
    assert off.start() < first_step, "a step of the history ran before the Off was stored:\n" + console[begun:][:2000]
    _in_order(console[off.start():], ERASED, STORED)
    assert len(rows) == 1 and rows[0][2] >= 110, rows


# ---- one unit for the rest, in file order --------------------------------------------------------------------------

@pytest.fixture(scope="module")
def main():
    """The unit of the other tests. `junk`: what the first three sectors of its data partition held before the boot."""
    junk = [random.Random(seed).randbytes(SECTOR) for seed in (1, 2, 3)]

    def prepare(flash: Path) -> None:
        with flash.open("r+b") as f:
            f.seek(_spiffs(flash))
            f.write(b"".join(junk))

    with SntpServer(SNTP_PORT, ["good"]):
        with chain_unit(_image(), _artifacts("main"), emu_timeout="2400s", nvs_args=("--sntp-server", GATEWAY),
                        prepare=prepare, **UNIT) as unit:
            _ev_rate(unit, AMPS)
            yield {**unit, "junk": junk}


def test_scenario_first_session_and_restart_between_the_erase_and_its_row(main):
    """Spec `session-history` "Charge with a pause" (the figures), "A session has the date of its plug-in" and "Partition
    with other data", design D4 "Restart". The first session is listed with the date of its plug-in and the charging time
    and energy the state showed. A restart asked while the sector is being erased (`history-hold`) waits for the erase,
    then for the row, and the list is there right after the start. On flash: the row alone in the first sector; the other
    sectors keep their old content.

    This vehicle was plugged in during the boot lock, whose readings carry no presence: its session opens, and is
    dated, when the lock is released (`$SB`, about 30 s after the start)."""
    unit = main
    _wait_wh(unit, 110)
    console, synced_ms, unix_s = _synced(unit)
    unlocked_at = unix_s + (int(UNLOCKED.search(console).group(1)) - synced_ms) / 1000
    session = _stop_charge(unit)
    _hook(unit, "/debug/history-hold", 400)
    start = len(emu_log(unit))
    sim(unit, "/api/ev/disconnect")
    _wait_line(unit, HELD, start)
    old = _restart(unit)
    before_step = emu_log(unit)[start:]
    _in_order(before_step, HELD, REQUESTED, ERASED, HELD, STORED, SETTLED, BANNER)
    assert "history (waited for it true)" in old, old[-1500:]
    assert before_step[:before_step.find(BANNER)].count(ERASED) == 1, "more than one erase for the first row"
    rows = _history(unit)
    assert len(rows) == 1, rows
    assert rows[0][1:] == (session["session_charge_time_s"], session["session_wh"]), (rows, session)
    _dated(rows[0], unlocked_at)
    first, second, third = _sectors(unit, 3)
    words = [int.from_bytes(first[i:i + 4], "little") for i in (4, 8, 12, 16)]
    assert first[:4] == b"\x01\xff\xff\xff" and words == [0, rows[0][0], rows[0][1], rows[0][2]], (first[:32], rows)
    assert first[32:] == b"\xff" * (SECTOR - 32), "something else in the first sector"
    assert [second, third] == unit["junk"][1:], "a sector other than the first was erased or written"


def test_scenario_small_session_and_restart_10_s_after_an_unplug(main):
    """Spec `session-history` "Faulty plug", "Closed sessions enter the history" (listed at once) and "Restart asked after
    an unplug". A session under 100 Wh is not listed. Its close is saved, so the close of the next session, within 60 s,
    must wait: that session is listed at the unplug before any flash write. A restart asked 10 s later saves the meter,
    stores the row, then resets; the list is the same after the start."""
    unit = main
    rows0 = _history(unit)
    _ev_rate(unit, SMALL_AMPS)
    _plug(unit)
    _wait_wh(unit, 5)
    small = _stop_charge(unit)
    assert 0 < small["session_wh"] < 100, small
    start = len(emu_log(unit))
    _unplug(unit)
    assert _history(unit) == rows0, "a session under 100 Wh was listed"
    _wait_line(unit, "config: store Energy ok=true", start)
    _ev_rate(unit, AMPS)
    at = _plug(unit)
    _wait_wh(unit, 120)
    start = len(emu_log(unit))
    _unplug(unit)
    rows = _history(unit)
    assert len(rows) == len(rows0) + 1 and rows[1:] == rows0 and rows[0][2] >= 120 and rows[0][1] > 0, (rows, rows0)
    _dated(rows[0], at)
    assert ENERGY_STORE not in emu_log(unit)[start:], "the meter was saved at once: the restart has nothing to wait for"
    _wait_guest_ms(unit, 10_000)
    assert ENERGY_STORE not in emu_log(unit)[start:], "saved before the restart was asked: nothing tested"
    old = _restart(unit)
    _in_order(old, REQUESTED, ENERGY_STORE, STORED, SETTLED)
    flush = FLUSH.search(old)
    assert flush and flush.groups() == ("Asked", "true") and "history (waited for it true)" in old, old[-1500:]
    assert ERASED not in old, "a second erase for the same sector"
    assert _history(unit) == rows


def test_scenario_restart_in_the_middle_of_a_charge(main):
    """Spec `session-history` "Restart during a session". An installer restart during a charge: one session at the unplug,
    with the date of its plug-in and the energy and time of before and after. A later restart reads the same list from
    flash."""
    unit = main
    rows0 = _history(unit)
    at = _plug(unit)
    before = _wait_wh(unit, 150)
    old = _restart(unit)
    flush = FLUSH.search(old)
    assert flush and flush.groups() == ("Asked", "true"), old[-1500:]
    _wait_wh(unit, before["session_wh"] + 100)
    session = _stop_charge(unit)
    assert session["session_charge_time_s"] > before["session_charge_time_s"], (before, session)
    start = len(emu_log(unit))
    _unplug(unit)
    rows = _history(unit)
    assert len(rows) == len(rows0) + 1 and rows[1:] == rows0, (rows, rows0)
    assert rows[0][1:] == (session["session_charge_time_s"], session["session_wh"]), (rows, session)
    _dated(rows[0], at)
    _wait_line(unit, STORED, start)
    _restart(unit)
    assert _history(unit) == rows, "another list from flash"


def test_scenario_power_cut_just_after_an_unplug(main):
    """Spec `session-history` "Power cut before the meter save". The open session is saved (by a restart), the vehicle
    leaves while the `config` task does not observe it (`config-delay`), and the chip is reset without a flush: flash as
    a cut after the unplug and before the meter save leaves it. The start without a vehicle closes the session with the
    values of that save and lists it once; a later restart still once."""
    unit = main
    rows0 = _history(unit)
    at = _plug(unit)
    _wait_wh(unit, 150)
    _restart(unit)
    session = _stop_charge(unit)
    _hook(unit, "/debug/config-delay", 60_000)
    start = len(emu_log(unit))
    sim(unit, "/api/ev/disconnect")
    wait_until(lambda: (s := try_state(unit)) and s["vehicle_connected"] is False, timeout_s=30,
               what="the vehicle gone", step_s=0.2)
    _wait_guest_ms(unit, 3000)
    assert ENERGY_STORE not in emu_log(unit)[start:], "the meter was saved after the unplug: nothing tested"
    banners = emu_log(unit).count(BANNER)
    assert _control(unit["emu_ctl"], "reset") == "ok"
    console = _wait_up(unit, banners, start)
    assert FLUSH.search(console) is None, "a chip reset flushed"
    boot = start + console.rfind(BANNER)
    rows = wait_until(lambda: len(r := _history(unit)) > len(rows0) and r, timeout_s=60,
                      what="the session listed after the start", step_s=0.5)
    assert len(rows) == len(rows0) + 1 and rows[1:] == rows0, (rows, rows0)
    assert 150 <= rows[0][2] <= session["session_wh"], (rows, session)
    assert 0 < rows[0][1] <= session["session_charge_time_s"], (rows, session)
    _dated(rows[0], at)
    _wait_line(unit, STORED, boot)
    _restart(unit)
    assert _history(unit) == rows, "the session is not listed once after another start"


def test_scenario_restart_while_a_row_is_written(main):
    """Design D4 "Restart": a restart asked while a row is being written (`history-hold`) waits for it; no row is cut and
    the list is whole right after the start."""
    unit = main
    rows0 = _history(unit)
    _plug(unit)
    _wait_wh(unit, 110)
    session = _stop_charge(unit)
    _hook(unit, "/debug/history-hold", 1000)
    start = len(emu_log(unit))
    sim(unit, "/api/ev/disconnect")
    _wait_line(unit, HELD, start)
    old = _restart(unit)
    before_step = emu_log(unit)[start:]
    _in_order(before_step, HELD, REQUESTED, STORED, SETTLED, BANNER)
    assert before_step.count(STORED) == 1, "stored twice"
    assert re.search(r"waited for observation \w+, store true,", old), old[-1500:]
    rows = _history(unit)
    assert rows[1:] == rows0 and rows[0][1:] == (session["session_charge_time_s"], session["session_wh"]), (rows, session)


def test_scenario_update_keeps_the_history(main):
    """Spec `session-history` "Update": another version of this tree is uploaded through the installer route; after the
    switch and its restart the list is the same. The test waits for the new image's mark, so that the factory reset of
    the next test does not roll the update back."""
    unit = main
    image = Path(os.environ.get("NOVA_L2_OTA_B",
                                Path(__file__).parents[2] / "firmware/esp32/dist/nova-test-esp32s3-b.bin"))
    if not image.is_file():
        _missing(f"{image} not found (set NOVA_L2_OTA_B; build.sh test esp32s3 --version-suffix b)")
    rows = _history(unit)
    assert len(rows) == 5, rows
    banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
    token = login(unit)["Authorization"].removeprefix("Bearer ")
    answer = curl_upload(types.SimpleNamespace(port=unit["port"]), image, unit["workdir"], token=token, retry_busy=True)
    assert answer["status"] == 202, answer
    _wait_up(unit, banners, start)
    status, info = api(unit, "GET", "/api/v1/info")
    assert status == 200 and info["build"].endswith(".b"), (status, info)
    assert _history(unit) == rows
    _wait_line(unit, "image: running slot marked valid", start, timeout_s=120)


def test_scenario_factory_reset_empties_the_history(main):
    """Spec `session-history` "New owner", design D5. A factory reset erases both sectors after mode Off is stored and
    before the first record, and no session comes back after a new commissioning (a new `nvs` partition written by
    `nova-nvs`; the data partition is left as the reset did)."""
    unit = main
    assert _history(unit), "nothing to clear"
    first, second = _sectors(unit, 2)
    assert first[:4] == b"\x01\xff\xff\xff" and second == unit["junk"][1], "not the flash this test is about"
    banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
    status, doc = api(unit, "POST", RESET, json.loads(CONFIRMED), session=True, timeout=40)
    assert (status, doc) == (202, {}), (status, doc)
    wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=REBOOT_WAIT_S, what="the unit to restart")
    wait_until(lambda: FRESH in emu_log(unit)[start:], timeout_s=60, what="the unit back, unclaimed", step_s=0.5)
    console = emu_log(unit)[start:]
    reset = console[:console.find(BANNER)]
    _in_order(reset, "config: UserStored", "history: sector 0 erased", "history: sector 1 erased", "config: Erased(",
              "config: factory reset complete")
    assert reset.find("config: Erased(") > reset.find("history: sector 1 erased"), "a record erased before the history"
    assert STORED not in reset and "history: erase of sector" not in reset, reset[-3000:]
    assert _sectors(unit, 2) == [b"\xff" * SECTOR] * 2, "the history is still on flash"

    nvs = nova_nvs_image(unit["workdir"], "again", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "",
                                                    "--installer-max-ma", "16000", "--phases", "1"])
    banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
    assert _control(unit["emu_ctl"], f"write-region {nvs_offset():#x} {nvs}") == "ok", "write-region"
    assert _control(unit["emu_ctl"], "reset") == "ok"
    console = _wait_up(unit, banners, start)
    assert "config: commissioned=true installer_max_ma=16000" in console[console.rfind(BANNER):], console[-3000:]
    login(unit)
    assert _history(unit) == [], "a session of the former owner"
    assert _sectors(unit, 2) == [b"\xff" * SECTOR] * 2
