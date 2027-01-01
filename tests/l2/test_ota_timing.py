"""L2: the update against a polling link and client commands (change m1-ota, task 3.3; spec `firmware-update`
"Update progress is visible to every client", "Control keeps running during an update", "An Off during an update is
stored within the configuration bound", "Nova images may be installed during a charge"). esp-emu esp32s3, the `test`
images A and B, on the chain of `test_reset.chain_unit` (the simulator behind nova-rapi-relay `--augment`, a vehicle
charging at 16 A, the link polling). One unit runs all the tests, in file order; updates alternate A and B.

- "Upload with a polling link": A -> B with the stats reset first. The upload time, the RAPI gaps (the console's
  `TX` and `RX` stamps from the first sector to the switch, and `/debug/stats`) and the pulse gaps are printed; no
  gap reaches 2000 ms, the link never goes down, the relay's heartbeat never expires.
- "Nova update during a charge": B -> A while charging at 16 A: the frame period (median and worst gap) against the
  30 s before it, and after the restart the resync of the new image (`$GV` first, no pulse, no run-state or boot-lock
  frame before its first `$SC`) with the simulator never above 16 A.
- "WebSocket client during an update": the state messages with a growing `firmware_update.received_bytes`, their
  spacing in guest time (the host-to-guest clock ratio is measured around the upload).
- "Off during an update": 22 runs, each an upload of the whole image with the last byte of its SHA-256 flipped (so
  every sector is erased, written and read back, then 422 `sha256`: no switch, no restart), an Off at a random moment
  (a seeded generator, printed) read against the guest uptime read just before it and the next `config: UserStored`.
- "Off just before the switch": the whole image but its last 100 B, then the tail with the Off at several offsets from
  it; each trial is a real switch. The Off is stored before the restart and the new image boots with mode Off.

All times are guest times of esp-emu unless noted (esp-emu runs at its own speed, so the host clock is not the
guest's): L2 indicative figures, never silicon. Switched on by NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1.
Logs in `artifacts/ota-timing/`.
"""
import os
import random
import re
import statistics
import threading
import time
from pathlib import Path

import pytest

from ota_chain import (ARTIFACTS, USER_STORED, VERIFIED, UPLOAD_STARTED, ChainEmu, Sampler, banners, chain_ota_unit,
                       login_token, ota_images, post_json, pulses, ratio, relay_state, rx_stamps, sample_clock,
                       stats, tx_stamps, uptime_ms, wait_charging, wait_confirmed, wait_confirmed_boot, worst_gap, _log, SWITCHED,
                       build_suffix, run_upload, window, after_last_banner, control_frames, otadata_now, park_vehicle,
                       sim_state, sim_status, start_charge, state_doc, wait_lock_released)
from test_http import http_request, wait_until
from test_ota import _erases, _otadata, _raw_upload, _read_answer, curl_upload
from test_scenarios import _ws
from test_ota import BANNER

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]
WORKDIR = ARTIFACTS / "ota-timing"
LINK_REPLY_TIMEOUT_MS = 2000
OFF_BOUND_MS = 1000


@pytest.fixture(scope="module")
def images():
    return ota_images(WORKDIR)


@pytest.fixture(scope="module")
def unit(images):
    with chain_ota_unit(images, WORKDIR / "unit") as emu:
        yield emu


def _other(emu: ChainEmu, images: dict) -> tuple[Path, str]:
    """The image the running one is not, and its suffix."""
    return (images["b"], "b") if build_suffix(emu) == "a" else (images["a"], "a")


def _update(emu: ChainEmu, images: dict, *, sampler: Sampler | None = None) -> dict:
    """One whole update to the other image, through curl: figures of the upload and of the restart."""
    body, suffix = _other(emu, images)
    wait_confirmed(emu)
    park_vehicle(emu)  # an upload is refused while a charge runs (m2-ota-not-while-charging): the vehicle waits in B
    # An update under the boot lock leaves no hand-over note: the unit then stays paused, and nothing charges after it
    # (nightly 51276919685, the upload began 4 s after the boot).
    wait_lock_released(emu)
    count, start = banners(emu), len(_log(emu))
    relay_start = len(emu.unit["relay_log"].read_text(errors="replace"))
    before = relay_state(emu)
    assert post_json(emu, "/debug/stats-reset", {})[0] == 200
    clock0 = sample_clock(emu)
    r = run_upload(emu, body, login_token(emu), retry_busy=True)
    r["_thread"].join(timeout=400)
    assert r.get("status") == 202, r
    try:
        gap_stats, at = stats(emu), time.monotonic()  # the 202 is out; the restart follows within 3 s: may not answer
    except Exception:  # noqa: BLE001
        gap_stats = at = None
    clock1 = (gap_stats["uptime_ms"], at) if gap_stats else None
    marked = wait_confirmed_boot(emu, count, suffix)
    console = _log(emu)[start:]
    boot_at = console.rfind(BANNER)
    during = console[:boot_at]
    began, switched = UPLOAD_STARTED.search(during), SWITCHED.search(during)
    assert began and switched, "no upload start or switch line"
    t0, t1 = int(began.group(1)), int(switched.group(1))
    seg = window(during, t0, t1)
    out = {"suffix": suffix, "curl_total_s": r["total_s"], "curl_first_s": r["first_s"],
           "guest_upload_ms": t1 - t0, "marked_ms": marked, "console": console, "boot_at": boot_at,
           "t0": t0, "t1": t1, "segment": seg, "relay_before": before, "relay_start": relay_start,
           "stats": gap_stats, "clock": (clock0, clock1), "ratio": ratio(clock0, clock1) if clock1 else None,
           "tx": [s for s, _ in tx_stamps(seg)], "rx": rx_stamps(seg), "pulses": pulses(seg),
           "sampler": sampler.finish() if sampler else None}
    return out


def _report(name: str, f: dict) -> None:
    rapi = (f["stats"] or {}).get("rapi", {})
    line = (f"3.3 {name}: upload {f['guest_upload_ms']} ms guest ({f['curl_total_s']:.1f} s host, first byte "
            f"{f['curl_first_s']:.1f} s), TX gap worst {worst_gap(f['tx'])} ms ({len(f['tx'])} frames), RX gap worst "
            f"{worst_gap(f['rx'])} ms, pulses {len(f['pulses'])} (gap worst {worst_gap(f['pulses'])} ms), "
            f"/debug/stats rapi {rapi}, mark {f['marked_ms']} ms after the boot")
    print(line)
    with (WORKDIR / "figures.txt").open("a") as fh:
        fh.write(line + "\n")


def test_scenario_upload_with_a_polling_link(unit, images):
    """A 1 MB Nova image is uploaded while the link polls the controller: no RAPI frame gap reaches the 2000 ms reply
    timeout (neither writes nor replies), the link never goes down, no heartbeat pulse is missed (the relay's model
    never expires), the charge goes on at 16 A. Records the upload time and the gaps."""
    sampler = Sampler(unit)
    sampler.start()
    f = _update(unit, images, sampler=sampler)
    _report("polling link", f)
    seg, console = f["segment"], f["console"]
    assert len(f["tx"]) > 20, f"too few frames in the update window: {len(f['tx'])}"
    assert worst_gap(f["tx"]) < LINK_REPLY_TIMEOUT_MS and worst_gap(f["rx"]) < LINK_REPLY_TIMEOUT_MS, f["segment"][-500:]
    assert "Link(Down)" not in console[:f["boot_at"]], "the link went down during the update"
    assert "HeartbeatMissed" not in console, "a heartbeat was missed"
    assert relay_state(unit)["hb_expired"] == f["relay_before"]["hb_expired"], "the relay's heartbeat expired"
    interval_s = int(f["relay_before"]["hb_interval"])
    assert worst_gap(f["pulses"]) < interval_s * 1000 * 2 // 3 or len(f["pulses"]) < 2, f["pulses"]
    if f["stats"]:
        assert f["stats"]["rapi"]["gap_worst_ms"] < LINK_REPLY_TIMEOUT_MS, f["stats"]["rapi"]
    amps = [row["amps"] for row in f["sampler"] if "amps" in row]
    print(f"simulator current over the update and the restart: min {min(amps)} max {max(amps)} ({len(amps)} samples)")
    assert max(amps) <= 16.0


def test_scenario_upload_during_a_charge(unit, images):
    """A vehicle charges at 16000 mA (state C on a fresh reading) and a valid Nova image is posted with the PIN: 409
    `charge_in_progress` (spec `firmware-update` "Upload during a charge", design D1), nothing is written (no erase,
    `otadata` byte-identical, no restart), no `$FS` or other run-state frame is sent, and the charge goes on at 16 A.
    The refusal comes from the admission check, so it is answered at once, not after a body drain beyond the usual."""
    start_charge(unit)
    otadata, erases, count = otadata_now(unit), _erases(unit), banners(unit)
    start = len(_log(unit))
    r = curl_upload(unit, images["b"], WORKDIR, token=login_token(unit))
    print(f"6.1 upload during a charge: curl status {r['status']} {r['code']} after {r['total_s']:.1f} s")
    assert (r["status"], r["code"]) == (409, "charge_in_progress"), r
    assert _erases(unit) == erases, "a refused upload erased flash"
    assert otadata_now(unit) == otadata and banners(unit) == count
    time.sleep(6)  # two polls past the refusal: a `$FS` for a hold that was raised late would show here
    text = _log(unit)[start:]
    assert not control_frames(text), f"a run-state frame was sent after a refused upload: {control_frames(text)}"
    assert "ota: upload" not in text.replace("ota: upload refused", ""), text[-600:]
    state = state_doc(unit)
    assert state["status"]["kind"] == "charging" and "firmware_update" not in state["closed_gates"], state
    assert sim_state(unit) == 3 and sim_status(unit)["actual_current"] >= 15.0, sim_status(unit)


def test_scenario_websocket_client_during_an_update(unit, images):
    """A WebSocket client stays connected while an update receives data: it gets state messages with a growing
    `firmware_update.received_bytes`, and no two state messages are closer than the 1000 ms rate limit (spacing read
    in guest time, from the host clock and the guest/host ratio measured around the upload)."""
    park_vehicle(unit)
    client = _ws(unit.unit)
    got: list[tuple[float, dict]] = []

    def reader() -> None:
        while True:
            try:
                msg = client.recv_json(timeout=60)
            except Exception:  # noqa: BLE001  (closed by the restart)
                return
            got.append((time.monotonic(), msg))

    t = threading.Thread(target=reader, daemon=True)
    t.start()
    f = _update(unit, images)
    t.join(timeout=60)
    _report("websocket", f)
    states = [(at, m["state"]) for at, m in got if m["type"] == "state"]
    updates = [(at, s["firmware_update"]) for at, s in states if s.get("firmware_update")]
    assert len(updates) >= 5, f"only {len(updates)} state messages with a firmware_update"
    received = [u["received_bytes"] for _, u in updates]
    print(f"3.3 websocket: {len(states)} state messages, {len(updates)} with progress, received_bytes "
          f"{received[0]} .. {received[-1]} of {updates[0][1]['total_bytes']}")
    assert received == sorted(received) and received[-1] > received[0], received
    ratio_ = f["ratio"] or 1.0
    gaps_ms = [(b - a) * 1000 * ratio_ for (a, _), (b, _) in zip(states, states[1:])]
    print(f"3.3 websocket: state message spacing in guest ms: min {min(gaps_ms):.0f}, median "
          f"{statistics.median(gaps_ms):.0f} (guest/host {ratio_:.2f})")
    # Spacing seen at the receiver, 10 % for the host clock's jitter. A frame delivered late (the guest or the host
    # stalled) shortens the next gap without the firmware sending early (esp32s3 nightly of 2026-12-15: 2504 ms
    # then 824 ms), so a short gap passes when it and the gap before it together span two periods. Two frames sent
    # back to back after a normal gap still fail.
    short = [(i, g) for i, g in enumerate(gaps_ms)
             if g < 0.9 * 1000 and (i == 0 or g + gaps_ms[i - 1] < 2 * 0.9 * 1000)]
    assert not short, (short, gaps_ms)


def _off_run(unit: ChainEmu, images: dict, rng: random.Random) -> dict:
    """One whole upload ending in 422 `sha256`, with an Off at a random moment of its first 20 s."""
    wait_confirmed(unit)
    park_vehicle(unit)
    body, _ = _other(unit, images)
    bad = bytearray(body.read_bytes())
    bad[-1] ^= 0xFF
    path = WORKDIR / "off-run.bin"
    path.write_bytes(bytes(bad))
    otadata = _otadata(unit, WORKDIR)
    result = run_upload(unit, path, login_token(unit), retry_busy=True)
    # The random moment counts from the admission: the hold's proof wait (up to 3 s, design D7) comes before the
    # body, and an Off sent during it would find no update running (nightly 2026-12-20: delays of 1.2 s and 1.7 s).
    wait_until(lambda: http_request(unit.port, "GET", "/api/v1/state", timeout=10)[2].get("firmware_update"),
               timeout_s=15, what="the upload admitted", step_s=0.1)
    delay = rng.uniform(1.0, 20.0)
    time.sleep(delay)
    before = uptime_ms(unit)
    status, _, _ = post_json(unit, "/api/v1/commands/mode", {"mode": "off"})
    assert status == 200, status
    state = http_request(unit.port, "GET", "/api/v1/state", timeout=10)[2]
    progress = state.get("firmware_update")
    stored = wait_until(lambda: next((int(m.group(1)) for m in USER_STORED.finditer(_log(unit))
                                      if int(m.group(1)) >= before), None), timeout_s=30, what="the Off stored",
                        step_s=0.1)
    latency = stored - before
    # Back to Normal, stored too, so the next run's Off is a change again.
    assert post_json(unit, "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
    again = uptime_ms(unit)
    wait_until(lambda: next((m for m in USER_STORED.finditer(_log(unit)) if int(m.group(1)) >= again), None),
               timeout_s=30, what="Normal stored", step_s=0.1)
    result["_thread"].join(timeout=400)
    assert (result["status"], result["code"]) == (422, "invalid_image") and result["doc"]["error"]["reason"] == "sha256", result
    assert _otadata(unit, WORKDIR) == otadata, "otadata changed by an update that did not switch"
    return {"delay_s": round(delay, 1), "latency_ms": latency, "progress": progress, "upload_s": result["total_s"]}


def test_scenario_off_during_an_update(unit, images):
    """22 runs: an update writes the whole slot (erase, write, read-back of every sector; refused at its last byte, so
    nothing switches and the unit does not restart) while a user Off arrives at a random moment: it is stored within
    1000 ms of the command (the figure is an upper bound: from the guest uptime read before the request to the
    `UserStored` line) and the update continues to its end."""
    rng = random.Random(20261213)
    runs = []
    for i in range(22):
        run = _off_run(unit, images, rng)
        print(f"3.3 off run {i + 1}: {run}")
        runs.append(run)
    latencies = [r["latency_ms"] for r in runs]
    inside = [r for r in runs if r["progress"]]
    line = (f"3.3 off during an update: {len(runs)} runs, {len(inside)} with the update running at the check, stored "
            f"after {min(latencies)}..{max(latencies)} ms (median {statistics.median(latencies)})")
    print(line)
    with (WORKDIR / "figures.txt").open("a") as fh:
        fh.write(line + "\n")
    assert len(inside) >= len(runs) - 1, runs
    assert max(latencies) < OFF_BOUND_MS, runs


_SETTLED_AT = re.compile(r"(\d+) +INFO +\S+: restart: configuration settled after")
_OFF_APPLIED = re.compile(r"(\d+) +INFO +\S+: charger: event \d+ Settings\(UserSettings \{ mode: Off")


def test_scenario_off_just_before_the_switch(unit, images):
    """The whole image but its last 100 B is received and its full sectors written; then the tail is sent and an Off is
    sent `offset` ms later, for several offsets, each a real switch. The Off is stored within 1000 ms of its command,
    before the restart (the line precedes the new boot), and the new image boots with mode Off. Records where the Off
    fell against the last sector's flash calls (`written and verified`)."""
    results = []
    # 100 to 160 ms: the Off lands in the restart's log flush (nightly 2026-12-16, offset 120 ms).
    for offset_ms in (0, 40, 80, 100, 120, 160):
        body, suffix = _other(unit, images)
        data = body.read_bytes()
        wait_confirmed(unit)
        park_vehicle(unit)
        count, start = banners(unit), len(_log(unit))
        erases0 = _erases(unit)["app"]
        full_sectors = (len(data) - 100) // 4096
        s = _raw_upload(unit, login_token(unit), len(data))
        s.sendall(data[:-100])
        wait_until(lambda: _erases(unit)["app"] - erases0 >= full_sectors, timeout_s=120, what="the full sectors erased",
                   step_s=0.5)
        time.sleep(2)  # the last full sector's write and read-back; well under the 10 s idle bound
        off = {}

        def send_off() -> None:
            time.sleep(offset_ms / 1000)
            try:
                off["before"] = uptime_ms(unit)
                off["status"] = post_json(unit, "/api/v1/commands/mode", {"mode": "off"})[0]
            except OSError as e:  # the unit restarted first: this Off came too late (recorded, not a failure)
                off["late"] = repr(e)

        t = threading.Thread(target=send_off)
        sent_at = uptime_ms(unit)
        t.start()
        s.sendall(data[-100:])
        answer, _, _ = _read_answer(s, 120)
        s.close()
        t.join()
        assert answer.startswith(b"HTTP/1.1 202") or off.get("status") == 200, answer[:200]
        wait_until(lambda: banners(unit) > count, timeout_s=120, what="the restart")
        text = _log(unit)[start:]
        text = text[:text.find(BANNER)]
        verified = VERIFIED.search(text)
        switched = SWITCHED.search(text)
        # Too late: refused by the restart, or (uptime below the tail's) read and answered by the new image.
        if "status" not in off or off["before"] < sent_at:
            print(f"3.3 off before the switch: offset {offset_ms} ms came after the restart "
                  f"({off.get('late', off)}): skipped")
            wait_confirmed_boot(unit, count, suffix)
            if "status" in off:
                assert post_json(unit, "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
            continue
        stored = next((int(m.group(1)) for m in USER_STORED.finditer(text) if int(m.group(1)) >= off["before"]), None)
        assert off["status"] == 200 and stored is not None, (off, stored, text[-1800:])
        landed = ("inside the last sector's calls" if verified and off["before"] < int(verified.group(1))
                  else "after the verification")
        # The restart's log flush: the Off applied by core 1 after the restart's first `settled` line, before the reset
        # (the fix of the nightly of 2026-12-16 sends the restart back to waiting there).
        settled = _SETTLED_AT.search(text)
        applied = next((int(m.group(1)) for m in _OFF_APPLIED.finditer(text) if int(m.group(1)) >= off["before"]), None)
        in_flush = bool(settled) and applied is not None and applied >= int(settled.group(1))
        row = {"offset_ms": offset_ms, "tail_sent_at": sent_at, "off_command_after": off["before"],
               "verified_at": int(verified.group(1)) if verified else None,
               "switched_at": int(switched.group(1)) if switched else None, "stored_at": stored,
               "stored_ms_after_command": stored - off["before"], "landed": landed, "in_flush": in_flush,
               "rewaited": "changed during the log flush" in text, "answer": answer[:12]}
        print(f"3.3 off before the switch: {row}")
        results.append(row)
        assert stored - off["before"] < OFF_BOUND_MS, row
        assert answer.startswith(b"HTTP/1.1 202"), answer[:200]
        wait_confirmed_boot(unit, count, suffix)
        state = http_request(unit.port, "GET", "/api/v1/state", timeout=10)[2]
        assert state["mode"] == "off", f"the new image did not boot with mode Off: {state['mode']}"
        assert post_json(unit, "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
    # Not asserted: whether an offset hits the flush window depends on the guest's speed; a nightly that never
    # hits it shows 0 here.
    hits = sum(r["in_flush"] for r in results)
    print(f"3.3 off before the switch: {hits} of {len(results)} Offs landed in the restart's log flush")
    with (WORKDIR / "figures.txt").open("a") as fh:
        fh.write(f"3.3 off before the switch: {results}\n")
        fh.write(f"3.3 off before the switch: {hits} of {len(results)} Offs in the restart's log flush\n")
    assert len(results) >= 2 and any(r["landed"].startswith("inside") for r in results), results


# ---- 6.8: the Off bound under the held reserve (change m2-ota-not-while-charging, design D7) -----------------------

OFF_RUNS = int(os.environ.get("NOVA_L2_OFF_RUNS", "10"))
HELD_OFF_BOUND_MS = 5000  # spec config "Storage latency when heap is low", design A13


def test_scenario_off_during_a_held_update_with_a_starved_cache(images):
    """`OFF_RUNS` runs, each a fresh chain unit with an aged map, the vehicle parked (the hold proven, held reserve), the
    read cache starved (`/debug/cache-lines` 0: no hot line), an upload of the whole image refused at its last byte, and
    at a random moment an installer store that collects, followed at once by a user Off with the requests of probe 0.2
    (uptime, heap, state) in between: the controller stays paused and the Off is stored within 5000 ms of the command
    (the figure is an upper bound: from the guest uptime read before the request to the `UserStored` line). The worst
    and the median are recorded. Spec "Off during a held update with a starved cache"."""
    import ota_store
    rng = random.Random(20261220)
    rows = [ota_store.one_run(images["a_merged"], images["b"], WORKDIR / "held-off", rng, run=i + 1, lines=0, streams=0)
            for i in range(OFF_RUNS)]
    summary = ota_store.record(WORKDIR / "held-off.json", rows, "6.8 held Off, 0 hot lines")
    with (WORKDIR / "figures.txt").open("a") as fh:
        fh.write(f"6.8 held update, starved cache: {summary}\n")
    admitted = [r for r in rows if r.get("from_uptime_read_ms") is not None]
    assert len(admitted) >= OFF_RUNS - 1, rows
    assert all(r["progress_at_off"] and r["off"] == 200 for r in admitted), admitted
    assert summary["from_uptime_read_ms"]["worst"] <= HELD_OFF_BOUND_MS, summary
    assert all(r["from_store_start_ms"] <= HELD_OFF_BOUND_MS for r in admitted), summary


def test_scenario_off_after_the_switch_under_a_starved_cache(images):
    """A held update with the cache starved has switched; the `config` task is then delayed 8 s (`/debug/config-delay`)
    and the user sets mode Off before the restart: the restart waits as an
    unattended restart (the log line "update switched, waiting up to 60 s for pending writes"), the Off is stored before the
    new image's boot, and the new image boots in mode Off. Spec "Off after the switch under a starved cache", I12."""
    from ota_chain import SWITCHING, state_doc
    from test_reset import chain_unit
    from ota_store import AGED
    wd = WORKDIR / "off-after-switch"
    with chain_unit(images["a_merged"], wd, emu_timeout="1800s", nvs_args=AGED) as unit:
        emu = ChainEmu(unit)
        wait_confirmed(emu)
        park_vehicle(emu)
        assert post_json(emu, "/debug/cache-lines", {"lines": 0})[0] == 200
        count, start = banners(emu), len(_log(emu))
        result = run_upload(emu, images["b"], login_token(emu), retry_busy=True)
        wait_until(lambda: SWITCHING.search(_log(emu)[start:]), timeout_s=300, what="the switch", step_s=0.02)
        assert post_json(emu, "/debug/config-delay", {"ms": 8000})[0] == 200
        status = post_json(emu, "/api/v1/commands/mode", {"mode": "off"})[0]
        result["_thread"].join(timeout=60)
        wait_until(lambda: banners(emu) > count, timeout_s=240, what="the restart")
        wait_until(lambda: build_suffix(emu) == "b", timeout_s=240, what="image b on the API")
        old = _log(emu)[start:]
        old = old[:old.find(BANNER)]
        print(f"6.8 Off after the switch: mode answer {status}, upload {result.get('status')}")
        assert status == 200 and result.get("status") == 202, (status, result)
        assert "restart: update switched, waiting up to 60 s for pending writes" in old, old[-1500:]
        stored = USER_STORED.search(old)
        assert stored, "the Off was not stored before the restart"
        assert state_doc(emu)["mode"] == "off", "the new image did not boot with mode Off"
        with (WORKDIR / "figures.txt").open("a") as fh:
            fh.write(f"6.8 Off after the switch under a starved cache: stored at {stored.group(1)} ms, restart waited, "
                     f"new image boots in Off\n")
