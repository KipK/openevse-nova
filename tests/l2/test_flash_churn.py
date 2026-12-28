"""L2: flash operations against the control core (change m1-firmware-integration, task 7.2, design D7 "Flash
ownership and the other core"; m1-config task 6.1 and design D6 "Write semantics and wear"; spec `config-storage`
"Flash churn with command traffic", "Back-to-back writes", "Flash operation in the single-core layout").

Each figure comes from the guest: `/debug/stats` (parked write and erase calls, the core-1 turn waited before each,
the calls that went on without one, parked reads, the longest flash call), `/api/v1/info` (sector erases by
partition, every image) and the console of the `test` image: one line before and one after each configuration
store (`config: store <key> begins|ok=..: calls .. reads .. nvs erases ..`, the running counts, so a store's
operations and duration are the differences), the snapshot that first shows mode Off (`config: observed mode Off,
read by the control turn at <ms> ms`, the start of m1-config D6 "Off stored within 1000 ms", whose end is
`config: UserStored`), and the image mark's hold of the `config` task. esp-emu runs the guest at its own speed:
durations are guest time, indicative of the order of the operation counts, not of silicon (L3: task 9.4).

What esp-emu does not show: whether core 1 would fault on a cache access while core 0 writes the flash (esp-emu
does not model the flash cache being disabled), real erase and read times, and the classic chip (its emulated
core 0 never leaves the Wi-Fi setup). Those are L3.

Switched on by NOVA_L2_HTTP=1 and NOVA_L2_CONTROL=1 (the chain tests) or NOVA_L2_CONFIG=1 (the mark), esp32s3
only. The churn lasts NOVA_L2_CHURN_S (600 s, the scenario's 10 minutes) and is a manual local soak, excluded from
every CI job like test_isolation.py (owner decision 2026-12-11): it also needs NOVA_L2_SOAK=1, which no workflow and
not tests/l2/ci-run.sh sets. The wear run (NOVA_L2_WEAR_WRITES user
writes through the API, 1000 by default: about 85 minutes) needs NOVA_L2_WEAR=1. Logs and a `figures.txt` in
`artifacts/flash-churn/`.
"""
import http.client
import json
import os
import re
import shutil
import threading
import time
from pathlib import Path

import pytest

from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import Emu, STATION, http_request, wait_until
from ws_client import WsClient
from test_image_validity import STATE_PENDING, seed_otadata
from test_reset import BANNER, CONFIRMED, RESET, chain_unit
from test_smoke_chain import _control

CHURN_S = int(os.environ.get("NOVA_L2_CHURN_S", "600"))
SPEC_STORM_S = 600  # spec `config-storage` "Erase storm during a charge": 10 minutes
STORM_S = int(os.environ.get("NOVA_L2_STORM_S", str(SPEC_STORM_S)))  # guest seconds
TRIAL = os.environ.get("NOVA_L2_TRIAL") == "1"  # a shortened soak is a code-path trial, never the scenario
WEAR_WRITES = int(os.environ.get("NOVA_L2_WEAR_WRITES", "1000"))
JSON_CT = {"Content-Type": "application/json"}
NO_TURN = "flash: no control turn within 100 ms"
STORE = re.compile(r"^\s*(\d+) +INFO +\S+: config: store (\w+) (begins|ok=(true|false)): calls (\d+) reads (\d+) "
                   r"nvs erases (\d+)$", re.M)
OBSERVED_OFF = re.compile(r"^\s*(\d+) +INFO +\S+: config: observed mode Off, read by the control turn at (\d+) ms$",
                          re.M)
USER_STORED = re.compile(r"^\s*(\d+) +INFO +\S+: config: UserStored$", re.M)
# Longest the core-0 executor may go without polling a due timer around a collecting store (`/debug/stats` `flash`
# `core0_lag_worst_us`, a 10 ms probe tick in test images; design D7, task 9.4).
CORE0_LAG_BOUND_MS = 100
# The read cache lines the firmware admits down to its HTTP heap floor (nvs-map `CACHE_HOT_LINES`, design D14).
HOT_LINES = 24
# m1-config "Settings survive a restart": an Off is stored within 1000 ms, or within the provisional 5000 ms when a
# store in flight collects with fewer than the hot lines of read cache (owner decision 2026-12-12; L3 task 9.4).
OFF_STORED_BOUND_MS = 1000
OFF_STORED_DEGRADED_BOUND_MS = 5000
# Free heap left by `/debug/heap-leave` for the low-heap case, above the cache's hot reserve (`/debug/stats` `flash`
# `cache_hot_reserve`: the HTTP floor plus the headroom of a WebSocket upgrade and an Off): the cache gets only a few
# lines, down to that reserve, and the upgrade and the Off must still get their buffers.
LOW_HEAP_ABOVE_RESERVE = 4096
CACHE_LINE = 512
WS_UPGRADE = re.compile(r"^\s*(\d+) +INFO +\S+: ws: upgrade, (\d+) B", re.M)
# `http.rs`: a connection the heap could not give a request buffer.
DROPPED = "no memory for a request buffer, connection dropped"
# The mark's stretch (test images: `/debug/config-delay` between its erase and its write), and the console line of it.
MARK_PAUSE_MS = 600
MARK_WAITS = re.compile(rf"hooks: otadata erased, the mark waits {MARK_PAUSE_MS} ms before its write")
MARK = re.compile(r"^\s*(\d+) +INFO +\S+: image: the mark held the config task (\d+) us$", re.M)


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


def _needs(*envs: str) -> None:
    for env in envs:
        if os.environ.get(env) != "1":
            pytest.skip(f"{env} not set")


def _image(layout: str) -> Path:
    if os.environ.get("NOVA_L2_CHIP", "esp32s3") != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    env = "NOVA_L2_IMAGE" if layout == "dual" else "NOVA_L2_SINGLE_IMAGE"
    path = Path(os.environ.get(env, ""))
    if not path.is_file():
        _missing(f"the {layout}-core test image not found: {path} (set {env})")
    if shutil.which("esp-emu") is None:
        _missing("esp-emu not on PATH")
    return path


def _root() -> Path:
    root = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "flash-churn"
    root.mkdir(parents=True, exist_ok=True)
    return root


def _workdir(name: str) -> Path:
    base = _root() / name
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _call(port: int, method: str, path: str, body: dict | None = None, auth: dict | None = None,
          timeout: float = 10.0):
    data = json.dumps(body).encode() if body is not None else b""
    headers = {**(JSON_CT if method in ("POST", "PUT") else {}), **(auth or {})}
    return http_request(port, method, path, host=STATION, headers=headers, body=data, timeout=timeout)


def _stats(port: int) -> dict:
    status, _, doc = _call(port, "GET", "/debug/stats")
    assert status == 200, (status, doc)
    return doc


def _erases(port: int) -> dict:
    status, _, doc = _call(port, "GET", "/api/v1/info")
    assert status == 200 and "flash_erases" in doc, (status, doc)
    return doc["flash_erases"]


def _settled_counts(port: int) -> tuple[dict, dict]:
    """`/debug/stats` and `/api/v1/info` erases from the same moment: a churn erase still in flight when the stop
    request returns may land between the two reads, so read stats, info, stats again and retry until the churn
    count did not move in between."""
    def sample():
        stats, erases = _stats(port), _erases(port)
        same = _stats(port)["flash"]["churn_erases"] == stats["flash"]["churn_erases"]
        return (stats, erases) if same else None
    return wait_until(sample, timeout_s=10, what="settled erase counters", step_s=0.1)


def stores(text: str) -> list[dict]:
    """Every finished store of the console: key, verdict, guest start and end (ms), and its write and erase calls,
    sector erases and reads (the differences of the running counts)."""
    out, begun = [], {}
    for m in STORE.finditer(text):
        at, key, what = int(m.group(1)), m.group(2), m.group(3)
        counts = tuple(int(m.group(i)) for i in (5, 6, 7))
        if what == "begins":
            begun[key] = (at, counts)
        elif key in begun:
            t0, c0 = begun.pop(key)
            out.append({"key": key, "ok": m.group(4) == "true", "t0": t0, "t1": at, "ms": at - t0,
                        "calls": counts[0] - c0[0], "reads": counts[1] - c0[1], "erases": counts[2] - c0[2]})
    return out


def off_latencies(text: str) -> list[tuple[int, int]]:
    """(seen at, ms until stored) for each Off the `config` task observed, from the snapshot read: `seen at` is the
    `read_at_ms` of the first snapshot `config` saw with mode Off, to the next `config: UserStored` line. Not the
    time the Off was applied: `config` observes nothing while a store is in flight, and core 1 republishes the
    snapshot every 500 ms, so the Off may have been applied up to that much earlier. A lower figure, never a bound;
    the tests bound the latency with `stored_after` from a guest time known to precede the apply."""
    stored = [int(m.group(1)) for m in USER_STORED.finditer(text)]
    out = []
    for m in OBSERVED_OFF.finditer(text):
        seen, read_at = int(m.group(1)), int(m.group(2))
        after = [t for t in stored if t >= seen]
        if after:
            out.append((read_at, after[0] - read_at))
    return out


def _summary(name: str, figures: dict) -> None:
    line = f"7.2 {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    with (_root() / "figures.txt").open("a") as f:
        f.write(line + "\n")


def stored_after(text: str, t_ms: int) -> int | None:
    """Guest time (ms) of the first `config: UserStored` at or after `t_ms`."""
    return next((int(m.group(1)) for m in USER_STORED.finditer(text) if int(m.group(1)) >= t_ms), None)


def _uptime_then_off(port: int) -> int:
    """Reads the guest uptime, then sends a user Off: the Off is applied after that uptime, so the time from it to the
    stored record bounds the Off's latency from above."""
    before = _stats(port)["uptime_ms"]
    status, _, _ = _call(port, "POST", "/api/v1/commands/mode", {"mode": "off"})
    assert status == 200, status
    return before


# --- churn with link polls and client commands ------------------------------------------------------------------

CYCLE = [
    ("POST", "/api/v1/commands/mode", {"mode": "off"}),
    ("GET", "/api/v1/state", None),
    ("POST", "/api/v1/commands/mode", {"mode": "normal"}),
    ("POST", "/api/v1/commands/permanent-limit", {"limit_ma": 12000}),
    ("POST", "/api/v1/commands/temporary-limit", {"limit_ma": 9000, "duration_s": 600}),
    ("POST", "/api/v1/commands/clear-temporary-limit", {}),
    ("POST", "/api/v1/commands/pause", {}),
    ("POST", "/api/v1/commands/resume", {}),
    ("POST", "/api/v1/commands/permanent-limit", {"limit_ma": 16000}),
    ("PUT", "/api/v1/installer/limits", {"max_current_ma": 15000, "phases": 1}),
    ("PUT", "/api/v1/installer/limits", {"max_current_ma": 16000, "phases": 1}),
]


def _traffic(port: int, auth: dict, until: float) -> dict:
    """Every command and installer changes, one request every 0.25 s until `until` (host clock): the answers by
    status and the requests that got none."""
    answers: dict[str, int] = {}
    unanswered: list[str] = []
    i = 0
    while time.monotonic() < until:
        method, path, body = CYCLE[i % len(CYCLE)]
        i += 1
        try:
            status, _, _ = _call(port, method, path, body, auth=auth if "installer" in path else None, timeout=15)
            answers[str(status)] = answers.get(str(status), 0) + 1
        except OSError as e:
            unanswered.append(f"{method} {path}: {e!r}")
        time.sleep(0.25)
    return {"answers": answers, "unanswered": unanswered, "requests": i}


@pytest.mark.parametrize("layout", ["dual", "single"])
def test_scenario_flash_churn_with_command_traffic(layout):
    """The flash-churn hook erases a scratch sector every 20 ms (continuous: each erase is spaced 20 ms from the
    previous operation) for NOVA_L2_CHURN_S, while the link polls the simulator and a client sends every command
    and installer changes. The firmware neither hangs nor restarts, every request is answered (no 5xx), every write
    and erase call had a control turn before it (single layout: nothing to park, the control thread runs between
    two operations), and the figures are recorded: the longest flash call and turn wait, parked reads (the record
    map's run-time reads under churn), the worst RAPI gap. A manual soak (NOVA_L2_SOAK=1), never run in CI."""
    _needs("NOVA_L2_HTTP", "NOVA_L2_CONTROL", "NOVA_L2_SOAK")
    image = _image(layout)
    with chain_unit(image, _workdir(f"churn-{layout}"), emu_timeout=f"{CHURN_S + 900}s") as unit:
        port, log = unit["port"], unit["emu_log"]
        start = len(log.read_text(errors="replace"))
        assert _call(port, "POST", "/debug/stats-reset")[0] == 200
        before, erased_before = _stats(port), _erases(port)
        assert _call(port, "POST", "/debug/flash-churn", {"period_ms": 20})[0] == 200
        traffic = _traffic(port, unit["auth"], time.monotonic() + CHURN_S)
        assert _call(port, "POST", "/debug/flash-churn", {"period_ms": 0})[0] == 200
        after, erased_after = _settled_counts(port)
        text = log.read_text(errors="replace")[start:]
    during = [s for s in stores(text) if s["t0"] >= before["uptime_ms"]]
    figures = {
        "guest_s": (after["uptime_ms"] - before["uptime_ms"]) // 1000,
        "churn_erases": after["flash"]["churn_erases"] - before["flash"]["churn_erases"],
        "info_other_erases": erased_after["other"] - erased_before["other"],
        "info_nvs_erases": erased_after["nvs"] - erased_before["nvs"],
        "flash": after["flash"], "rapi": after["rapi"], "control_turns": after["control"]["turns"],
        "stores": len(during), "worst_store": max(during, key=lambda s: s["ms"], default=None),
        "traffic": {k: v for k, v in traffic.items() if k != "unanswered"},
        "link_down_lines": text.count("Link(Down)"),
    }
    _summary(f"churn-{layout}", figures)
    assert BANNER not in text, "the firmware restarted"
    assert not traffic["unanswered"], traffic["unanswered"][:5]
    assert not [s for s in traffic["answers"] if s.startswith("5")], traffic["answers"]
    assert after["flash"]["churn_errors"] == 0, after["flash"]
    # At least half the nominal rate: one erase per 20 ms is 50 a second of guest time.
    assert figures["churn_erases"] >= figures["guest_s"] * 25, figures
    # No session ends in this run, so the session history erases nothing (it would count here too).
    assert figures["info_other_erases"] == figures["churn_erases"], "the scratch sector counts as other"
    assert after["flash"]["ops"] >= figures["churn_erases"] and after["flash"]["ops_without_turn"] == 0, after["flash"]
    assert NO_TURN not in text
    assert after["flash"]["reads"] > 0 and during, "no record map store (and its reads) during the churn"
    assert all(s["ok"] for s in during), during
    assert "Guru Meditation" not in text and "panicked" not in text


_TX_SEQ = re.compile(r"^\s*(\d+) INFO +rapi: \d+ TX (\$\S+(?: [^:\\^]+)*?) :([0-9A-F]{2})\^", re.M)
_RX_SEQ = re.compile(r"^\s*(\d+) INFO +rapi: \d+ RX \$(?:OK|NK)\b.* :([0-9A-F]{2})\^", re.M)


def _failed_attempts(console: str) -> tuple[int, int, list[str]]:
    """(frames written, written frames that got no reply with their seq id, those frames that Nova did not write
    again as its next frame of that command): a frame lost to a pause is a TX with no RX of its seq id, and the retry
    is the same command body written again, with a new seq id, before any other command."""
    sent = [(m.group(2), m.group(3)) for m in _TX_SEQ.finditer(console)]
    answered = {m.group(2) for m in _RX_SEQ.finditer(console)}
    lost, unrecovered = 0, []
    for i, (body, seq) in enumerate(sent[:-3]):  # the last few may still be in flight when the window closes
        if seq in answered:
            continue
        lost += 1
        if body not in {b for b, _ in sent[i + 1:i + 3]}:
            unrecovered.append(body)
    return len(sent), lost, unrecovered


def test_scenario_erase_storm_during_a_charge():
    """Spec `config-storage` "Erase storm during a charge" (m1-config 6.2 smoke, change task 8.5): configuration
    sector erases once every 2 s (the flash-churn hook at 2000 ms) for 10 minutes of guest time while the controller
    is polled and a vehicle charges. The RAPI link never goes down (no `Link(` event at all in the window), no
    heartbeat pulse is missed (the relay's heartbeat never expires and the gap between two `$SY` pulses Nova wrote
    stays within two pulse periods), nothing restarts, every erase succeeded and had a control turn before it, and every
    frame lost to a pause (a written frame with no reply for its seq id) was written again as the next frame of its
    command. esp-emu does not model the flash cache being disabled, so L2 can find lost frames only if the guest's own
    scheduling loses them; the count is recorded (figures.txt). L2 smoke: the real answer, with the controller on
    silicon and a real cache, is L3 (tasks 9.4 and 1.8). A manual soak (NOVA_L2_SOAK=1), never run in CI;
    NOVA_L2_STORM_S with NOVA_L2_TRIAL=1 shortens it for a trial of the code path."""
    _needs("NOVA_L2_HTTP", "NOVA_L2_CONTROL", "NOVA_L2_SOAK")
    if STORM_S < SPEC_STORM_S and not TRIAL:
        pytest.fail(f"NOVA_L2_STORM_S={STORM_S} is shorter than the scenario's {SPEC_STORM_S} s: "
                    "set NOVA_L2_TRIAL=1 for a trial of the code path")
    image = _image("dual")
    with chain_unit(image, _workdir("storm"), emu_timeout=f"{STORM_S * 4 + 900}s") as unit:
        port, log = unit["port"], unit["emu_log"]
        wait_until(lambda: _call(port, "GET", "/api/v1/state")[2]["status"]["kind"] == "charging", timeout_s=180,
                   what="the charge to start", step_s=2)
        reply = _control(unit["relay_ctl"], "state")
        relay_before = dict(kv.split("=", 1) for kv in reply[3:].split())
        interval_s = int(relay_before["hb_interval"])
        assert interval_s > 0, relay_before
        assert _call(port, "POST", "/debug/stats-reset")[0] == 200
        start, relay_from = len(log.read_text(errors="replace")), len(unit["relay_log"].read_text(errors="replace"))
        before, erased_before = _stats(port), _erases(port)
        assert _call(port, "POST", "/debug/flash-churn", {"period_ms": 2000})[0] == 200
        host_from = time.monotonic()
        while True:
            time.sleep(15)
            assert unit["emu"].poll() is None, "esp-emu exited during the storm"
            now = _stats(port)
            if now["uptime_ms"] - before["uptime_ms"] >= STORM_S * 1000:
                break
            assert time.monotonic() - host_from < STORM_S * 4 + 120, "the storm did not reach its length in time"
        assert _call(port, "POST", "/debug/flash-churn", {"period_ms": 0})[0] == 200
        after, erased_after = _settled_counts(port)
        text = log.read_text(errors="replace")[start:]
        relay_text = unit["relay_log"].read_text(errors="replace")[relay_from:]
        reply = _control(unit["relay_ctl"], "state")
        relay_after = dict(kv.split("=", 1) for kv in reply[3:].split())
        state = _call(port, "GET", "/api/v1/state")[2]
    guest_s = (after["uptime_ms"] - before["uptime_ms"]) // 1000
    pulses = [int(m.group(1)) for m in re.finditer(r"^\s*(\d+) INFO +rapi: \d+ TX \$SY :", text, re.M)]
    pulse_gaps = [b - a for a, b in zip(pulses, pulses[1:])]
    written, lost, unrecovered = _failed_attempts(text)
    figures = {
        "guest_s": guest_s, "churn_erases": after["flash"]["churn_erases"] - before["flash"]["churn_erases"],
        "info_other_erases": erased_after["other"] - erased_before["other"], "flash": after["flash"],
        "rapi": after["rapi"], "frames_written": written, "frames_without_reply": lost,
        "lost_not_retried": unrecovered, "pulses": len(pulses), "pulse_gap_worst_ms": max(pulse_gaps, default=None),
        "hb_interval_s": interval_s, "hb_expired_before_after": [relay_before["hb_expired"], relay_after["hb_expired"]],
        "stuck_turns": after["control"]["stuck_turns"], "trial": STORM_S < SPEC_STORM_S,
    }
    _summary("erase-storm", figures)
    assert BANNER not in text, "the firmware restarted"
    assert "Link(" not in text, f"the link changed state: {[l for l in text.splitlines() if 'Link(' in l][:5]}"
    assert state["link"] == "up" and state["status"]["kind"] == "charging", state
    # The storm happened: one erase per 2 s of guest time, at least half of them (as the 20 ms churn's bound).
    assert figures["churn_erases"] >= guest_s // 2 * 0.5 and figures["churn_erases"] >= 1, figures
    assert after["flash"]["churn_errors"] == 0, after["flash"]
    assert after["flash"]["ops_without_turn"] == 0 and NO_TURN not in text, after["flash"]
    # Heartbeat: pulses every interval/3 (10 s), never a gap of a whole interval, the relay's model never expired.
    assert len(pulses) >= guest_s // (interval_s // 3) // 2, f"too few pulses: {figures}"
    assert max(pulse_gaps) < interval_s * 1000 * 2 // 3, f"a pulse period was missed: {figures}"
    assert "heartbeat expired" not in relay_text and relay_after["hb_expired"] == relay_before["hb_expired"], figures
    assert not unrecovered, f"frames lost and not written again: {unrecovered}"
    assert after["control"]["stuck_turns"] == 0 and "Guru Meditation" not in text and "panicked" not in text


@pytest.mark.parametrize("layout", ["dual", "single"])
def test_scenario_back_to_back_writes(layout):
    """A confirmed factory reset stores its Off, then erases every record, back to back: every write and erase call
    of the sequence had a completed control turn before it (no `no control turn` line from the reset to the
    restart), and the operations are recorded."""
    _needs("NOVA_L2_HTTP", "NOVA_L2_CONTROL")
    image = _image(layout)
    with chain_unit(image, _workdir(f"reset-{layout}")) as unit:
        port, log = unit["port"], unit["emu_log"]
        start = len(log.read_text(errors="replace"))
        status, _, doc = _call(port, "POST", RESET, json.loads(CONFIRMED), auth=unit["auth"])
        assert status == 202, (status, doc)
        # The banner of the boot cut short by chain_unit's EN reset may already be in the log: wait for a new one.
        wait_until(lambda: BANNER in log.read_text(errors="replace")[start:], timeout_s=120, what="the restart")
        console = log.read_text(errors="replace")[start:]
    console = console[:console.find(BANNER)]
    done = stores(console)
    figures = {"stores": [(s["key"], s["calls"], s["ms"]) for s in done], "calls": sum(s["calls"] for s in done)}
    _summary(f"reset-{layout}", figures)
    assert "config: factory reset complete" in console
    assert len(done) >= 2 and figures["calls"] >= 2, figures
    assert NO_TURN not in console, "an operation went on without a control turn"


# --- an Off behind another record's collecting store (m1-config D6, safety review of task 7.2) ------------------

@pytest.mark.parametrize("cache_lines,low_heap,six_keys", [
    (None, False, False), (HOT_LINES, False, False), (16, False, False), (0, False, False), (HOT_LINES, True, False),
    (None, False, True),
], ids=["whole-cache", "hot-lines-only", "16-lines", "no-cache", "low-heap", "six-keys"])
def test_off_behind_a_collecting_installer_store(cache_lines, low_heap, six_keys):
    """m1-config D6 "Off stored within 1000 ms" with the Off queued behind another record's store that collects
    garbage: the unit's map is aged (`nova-nvs --aged-for-installer-ma`) so that the next installer store of 20 A
    erases a sector; an installer PUT starts that store and an Off is sent as soon as it begins. The Off cannot
    preempt the store in flight (the `config` task only orders it ahead of queued jobs), so it waits for the whole
    collection. The Off is sent only after the store began, so the time from the store's start to the Off's stored
    record bounds its latency from above: asserted < 1000 ms with the hot lines of read cache, ≤ 5000 ms below them
    (the degraded case of m1-config "Storage latency when heap is low"; either way the Off is applied without
    waiting for the store, m1-config "Off applies before it is stored", which `off == 200` shows). Run with the whole read cache, with the lines the
    firmware admits down to its HTTP headroom, 16 and none (`/debug/cache-lines`, design D7/D14: a store while the
    UI holds heap; the figures are in D7), and at low heap (`/debug/heap-leave`, `LOW_HEAP_ABOVE_RESERVE` above the
    cache's hot reserve, so the cache gets only a few lines and fills down to that reserve): a WebSocket client
    connects during the store, then the Off arrives on a fresh connection; both must get their buffers (no
    connection dropped). `six-keys` (m2-phases-energy-meter task 6.5, design A11): the map also holds the `energy` and
    `provisioning` records (`--with-energy` and an AP password), the worst case of a collecting store with the sixth
    key; the Off bound is the same, and the figure is recorded in `figures.txt`."""
    _needs("NOVA_L2_HTTP", "NOVA_L2_CONTROL")
    name = "off-behind-gc" if cache_lines is None else f"off-behind-gc-{cache_lines}-lines"
    if low_heap:
        name += "-low-heap"
    if six_keys:
        name += "-six-keys"
    with chain_unit(_image("dual"), _workdir(name),
                    nvs_args=("--aged-for-installer-ma", "20000", *(("--with-energy",) if six_keys else ())),
                    secrets={"ap_psk": "aged-ap-psk-1"} if six_keys else None) as unit:
        port, log = unit["port"], unit["emu_log"]
        if cache_lines is not None:
            assert _call(port, "POST", "/debug/cache-lines", {"lines": cache_lines})[0] == 200
        held, leave = None, None
        hot_reserve = _stats(port)["flash"]["cache_hot_reserve"]
        if low_heap:
            leave = hot_reserve + LOW_HEAP_ABOVE_RESERVE
            status, _, held = _call(port, "POST", "/debug/heap-leave", {"bytes": leave})
            assert status == 200, (status, held)
            # The hook really held heap: the case is not vacuous.
            assert held["held"] > 0 and held["free"] <= leave + 1024, (leave, held)
        assert _call(port, "POST", "/debug/stats-reset", {})[0] == 200
        start = len(log.read_text(errors="replace"))
        put: list[int] = []
        request = threading.Thread(target=lambda: put.append(_call(
            port, "PUT", "/api/v1/installer/limits", {"max_current_ma": 20000, "phases": 1}, auth=unit["auth"])[0]))
        request.start()
        wait_until(lambda: "config: store Installer begins" in log.read_text(errors="replace")[start:],
                   timeout_s=30, what="the installer store", step_s=0.02)
        ws = None
        if low_heap:
            ws = WsClient.connect(port, host=STATION, timeout=15)
        try:
            off = _call(port, "POST", "/api/v1/commands/mode", {"mode": "off"})[0]
        except (OSError, http.client.HTTPException) as e:
            off = repr(e)
        request.join(timeout=60)
        if off == 200:
            wait_until(lambda: USER_STORED.search(log.read_text(errors="replace")[start:]), timeout_s=30,
                       what="the Off stored", step_s=0.2)
        text = log.read_text(errors="replace")[start:]
        stats = _stats(port)
        flash = stats["flash"]
        lag_ms = flash["core0_lag_worst_us"] // 1000
        wait_ms = flash["core0_wait_worst_us"] // 1000
        if ws is not None:
            ws.close()
    installer = [s for s in stores(text) if s["key"] == "Installer"]
    assert DROPPED not in text, f"a connection was dropped for want of heap (Off: {off})"
    assert put and 200 <= put[0] < 300 and off == 200, (put, off)
    assert installer and installer[0]["ok"] and installer[0]["erases"] == 1, \
        "the installer store did not collect garbage: the aged image missed"
    stored_at = stored_after(text, installer[0]["t0"])
    assert stored_at is not None, "the Off was not stored"
    figures = {"installer_store": installer[0], "off_stored_ms_after_the_store_began": stored_at - installer[0]["t0"],
               "off_seen_in_snapshot": off_latencies(text), "core0_lag_worst_ms": lag_ms,
               "core0_wait_worst_ms": wait_ms, "core0_wait": stats["core0_wait"], "cache_lines_cap": flash["cache_lines_cap"], "cache_heap_free_worst": flash["cache_heap_free_worst"],
               "heap_held": held, "cache_hot_reserve": hot_reserve, "store_worst": flash["store_worst"]}
    if low_heap:
        upgrade = WS_UPGRADE.search(text)
        figures["ws_upgrade"] = upgrade and (int(upgrade.group(1)), int(upgrade.group(2)))
    _summary(name, figures)
    if low_heap:
        # The WebSocket upgrade happened while the store ran, and the cache filled down to its hot reserve (its
        # refused ask saw less than one more line or table above it): the headroom was really put to the test.
        assert upgrade and installer[0]["t0"] <= int(upgrade.group(1)) <= installer[0]["t1"], figures
        assert flash["cache_heap_free_worst"] < hot_reserve + 2 * CACHE_LINE, figures
        # The cache served the store: the WebSocket's own allocation alone also meets the bound above.
        assert installer[0]["reads"] < 10_000, figures
    # The store timing of test images (task 9.4 on silicon): the longest store since the reset is the installer's,
    # its parts add up to its duration, and the map made at least as many read calls as reached the flash.
    worst = flash["store_worst"]
    parts = ("flash_op_us", "paced_wait_us", "yield_us", "cache_read_us", "preempted_us", "hold_retry_us", "other_us")
    assert worst["flash_reads"] == installer[0]["reads"], figures
    assert worst["logical_reads"] >= worst["flash_reads"] > 0, figures
    assert sum(worst[p] for p in parts) <= worst["total_us"] <= installer[0]["ms"] * 1000 + 2000, figures
    degraded = low_heap or (cache_lines is not None and cache_lines < HOT_LINES)
    if degraded:
        assert figures["off_stored_ms_after_the_store_began"] <= OFF_STORED_DEGRADED_BOUND_MS, figures
    else:
        assert figures["off_stored_ms_after_the_store_began"] < OFF_STORED_BOUND_MS, figures
    # Design D7 (task 9.4): the map's read cache keeps a collecting store from holding the core-0 executor for
    # seconds (3,287 ms store, 2.3 s HTTP stall at L3 before it).
    assert lag_ms < CORE0_LAG_BOUND_MS, figures


def test_off_whose_own_store_collects():
    """m1-config D6 "Off stored within 1000 ms" with the Off's own store collecting garbage, made deterministic: the
    unit's map is aged (`nova-nvs --aged-for-installer-ma`) until a store of an installer record would collect, and
    one of the user record too, so the Off's store collects. From the guest uptime read before the POST to the
    stored record bounds the latency from above: asserted < 1000 ms."""
    _needs("NOVA_L2_CONFIG")
    workdir = _workdir("own-gc")
    nvs = nova_nvs_image(workdir, "aged", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "",
                                           "--installer-max-ma", "16000", "--phases", "1", "--user-limit-ma", "16000",
                                           "--aged-for-installer-ma", "20000"])
    emu = Emu("esp32s3", copy_with_nvs(_image("dual"), workdir, "aged", nvs), workdir / "aged.log", timeout_s=180)
    try:
        wait_until(lambda: _call(emu.port, "GET", "/debug/stats")[0] == 200, timeout_s=90, what="HTTP")
        assert _call(emu.port, "POST", "/debug/stats-reset", {})[0] == 200
        before = _uptime_then_off(emu.port)
        wait_until(lambda: USER_STORED.search(emu.log.read_text(errors="replace")), timeout_s=60,
                   what="the Off stored", step_s=0.2)
        text = emu.log.read_text(errors="replace")
        lag_ms = _stats(emu.port)["flash"]["core0_lag_worst_us"] // 1000
    finally:
        emu.stop()
    user = [s for s in stores(text) if s["key"] == "User"]
    assert user and user[0]["ok"] and user[0]["erases"] == 1, "the Off's store did not collect: the aged image missed"
    stored_at = stored_after(text, before)
    assert stored_at is not None, "the Off was not stored"
    figures = {"store": user[0], "off_stored_ms_after_the_uptime_read": stored_at - before,
               "off_seen_in_snapshot": off_latencies(text), "core0_lag_worst_ms": lag_ms}
    _summary("own-gc", figures)
    assert figures["off_stored_ms_after_the_uptime_read"] < 1000, figures
    assert lag_ms < CORE0_LAG_BOUND_MS, figures


def test_off_behind_a_collecting_normal_store_without_cache():
    """m1-config "Storage latency when heap is low": the 5000 ms bound counts from the Off, a user store already in
    flight included. The unit's map is aged so that the next user store collects, its user record is Off; the cache
    gets no line (`/debug/cache-lines` 0, the slowest degraded store); a Normal starts that store and an Off is sent
    as soon as it begins. The Normal's store cannot be preempted, so the stored mode stays Normal until the Off's
    own store (the next user store) ends: from the guest uptime read before the Off to that store's end, asserted
    ≤ 5000 ms. The Off itself is applied before the Normal's store ends (m1-config "Off applies before it is
    stored")."""
    _needs("NOVA_L2_CONFIG")
    workdir = _workdir("normal-gc")
    nvs = nova_nvs_image(workdir, "aged", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "",
                                           "--installer-max-ma", "16000", "--phases", "1", "--user-off",
                                           "--aged-for-installer-ma", "20000"])
    emu = Emu("esp32s3", copy_with_nvs(_image("dual"), workdir, "aged", nvs), workdir / "aged.log", timeout_s=180)
    try:
        wait_until(lambda: _call(emu.port, "GET", "/debug/stats")[0] == 200, timeout_s=90, what="HTTP")
        assert _call(emu.port, "POST", "/debug/cache-lines", {"lines": 0})[0] == 200
        start = len(emu.log.read_text(errors="replace"))
        assert _call(emu.port, "POST", "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
        wait_until(lambda: "config: store User begins" in emu.log.read_text(errors="replace")[start:],
                   timeout_s=30, what="the Normal store", step_s=0.02)
        before = _uptime_then_off(emu.port)
        answered = _stats(emu.port)["uptime_ms"]
        wait_until(lambda: len(USER_STORED.findall(emu.log.read_text(errors="replace")[start:])) >= 2,
                   timeout_s=60, what="the Off stored", step_s=0.2)
        text = emu.log.read_text(errors="replace")[start:]
    finally:
        emu.stop()
    user = [s for s in stores(text) if s["key"] == "User"]
    assert len(user) >= 2, user
    normal, off = user[0], user[1]
    assert normal["ok"] and normal["erases"] == 1 and normal["t0"] <= before <= normal["t1"], \
        f"the Normal's store did not collect, or the Off was not sent while it ran: {user}"
    assert off["ok"] and off["t0"] >= normal["t1"], user
    figures = {"normal_store": normal, "off_store": off, "off_stored_ms_after_the_uptime_read": off["t1"] - before,
               "off_answered_at": answered}
    _summary("normal-gc-0-lines", figures)
    # m1-config "Off applies before it is stored": the 200 is core 1's reply after the Off was applied, and the
    # uptime read after it still falls inside the Normal's store.
    assert answered < normal["t1"], figures
    assert figures["off_stored_ms_after_the_uptime_read"] <= OFF_STORED_DEGRADED_BOUND_MS, figures


# --- an Off during the image mark (task 6.3) --------------------------------------------------------------------

def _marked_unit(image: Path, workdir: Path, name: str) -> Emu:
    """A commissioned unit on esp-emu's network, no controller, `otadata` pending: the mark runs about 31 s after
    the start."""
    nvs = nova_nvs_image(workdir, name, ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "",
                                         "--installer-max-ma", "16000", "--phases", "1", "--user-limit-ma", "16000"])
    flash = copy_with_nvs(image, workdir, name, nvs)
    seed_otadata(flash, STATE_PENDING)
    return Emu("esp32s3", flash, workdir / f"{name}.log", timeout_s=180)


def _wait_log(emu: Emu, *patterns: re.Pattern, timeout_s: float = 120) -> str:
    return wait_until(lambda: (lambda t: t if all(p.search(t) for p in patterns) else None)(
        emu.log.read_text(errors="replace")), timeout_s=timeout_s, what="the console lines", step_s=0.5)


def test_off_during_the_image_mark():
    """The mark of task 6.3 (one `otadata` erase and one write, on the `config` task) with a user Off applied while
    it runs: the Off waits for it. The mark lasts about 22 ms, too short to aim at from the host (CI run
    48989826654 missed it 8 times), so the test stretches it: `/debug/config-delay` makes the mark wait
    `MARK_PAUSE_MS` between its erase and its write (test images only, task 10.1), the host sends the Off as soon as
    the console shows that wait, after setting the delay back to 0 (so the `config` task observes the Off's snapshot
    without one). The Off is then applied inside the mark (asserted from the guest uptime read before it). Two
    bounds, both asserted < 1000 ms (m1-config D6): from that reading to the stored record (it includes what was
    left of the pause), and an Off arriving at the very start of an unstretched mark: the Off's own request (from
    the uptime read before it to the one after its answer: it ran inside the pause), the mark's own time (its hold
    less the pause) and the time from the mark's end to the stored record."""
    _needs("NOVA_L2_CONFIG")
    image = _image("dual")
    workdir = _workdir("mark")
    emu = _marked_unit(image, workdir, "mark")
    try:
        wait_until(lambda: _call(emu.port, "GET", "/debug/stats")[0] == 200, timeout_s=90, what="HTTP")
        assert _call(emu.port, "POST", "/debug/config-delay", {"ms": MARK_PAUSE_MS})[0] == 200
        wait_until(lambda: MARK_WAITS.search(emu.log.read_text(errors="replace")), timeout_s=120,
                   what="the mark's wait", step_s=0.02)
        assert _call(emu.port, "POST", "/debug/config-delay", {"ms": 0})[0] == 200
        before = _uptime_then_off(emu.port)
        answered = _stats(emu.port)["uptime_ms"]
        text = _wait_log(emu, MARK, USER_STORED, timeout_s=60)
    finally:
        emu.stop()
    m = MARK.search(text)
    end, held = int(m.group(1)), int(m.group(2)) // 1000
    stored_at = stored_after(text, before)
    assert stored_at is not None, "the Off was not stored"
    figures = {"mark": (end - held, end), "pause_ms": MARK_PAUSE_MS, "uptime_read": before,
               "inside": end - held <= before <= end, "stored_ms_after_the_uptime_read": stored_at - before,
               "off_request_ms": answered - before, "unstretched_mark_ms": held - MARK_PAUSE_MS,
               "stored_ms_after_the_mark": stored_at - end, "seen_in_snapshot": off_latencies(text)}
    figures["off_at_the_start_of_an_unstretched_mark_ms"] = (figures["off_request_ms"] + figures["unstretched_mark_ms"]
                                                             + figures["stored_ms_after_the_mark"])
    _summary("mark", figures)
    assert figures["inside"], f"the Off was not sent while the mark ran: {figures}"
    assert figures["stored_ms_after_the_uptime_read"] < 1000, figures
    assert figures["off_at_the_start_of_an_unstretched_mark_ms"] < 1000, figures


# --- wear through the API (m1-config D6) ------------------------------------------------------------------------

def test_wear_of_user_writes_through_the_api():
    """NOVA_L2_WEAR_WRITES user writes through the API (mode Off, then Normal with a new permanent limit; the Normal
    floor of 10 s sets the pace; no temporary limit: this unit has no wall clock, so the API refuses one): the
    `nvs` sector erases per write, garbage collection included, from `/api/v1/info` and the per-store lines; the
    worst store with garbage collection (calls, reads, guest duration) and the worst Off latency from the snapshot
    read (`off_latencies`: a lower figure, checked < 1000 ms; the upper bounds of D6 "Off stored within 1000 ms" are
    asserted by `test_off_whose_own_store_collects` and `test_off_behind_a_collecting_installer_store`). L1 `tools/nova-nvs/tests/wear.rs` replays this sequence (pattern `L2Wear`): 0.0062
    erases per write in the steady state, at most 18 calls and 59,165 reads per store."""
    _needs("NOVA_L2_HTTP", "NOVA_L2_WEAR")
    image = _image("dual")
    workdir = _workdir("wear")
    nvs = nova_nvs_image(workdir, "wear", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "",
                                           "--installer-max-ma", "32000", "--phases", "1", "--user-limit-ma", "16000"])
    emu = Emu("esp32s3", copy_with_nvs(image, workdir, "wear", nvs), workdir / "wear.log",
              timeout_s=WEAR_WRITES * 6 + 900)

    def stored() -> int:
        return len(USER_STORED.findall(emu.log.read_text(errors="replace")))

    try:
        wait_until(lambda: _call(emu.port, "GET", "/debug/stats")[0] == 200, timeout_s=90, what="HTTP")
        start = _erases(emu.port)
        i = 0
        while stored() < WEAR_WRITES:
            n = stored()
            assert _call(emu.port, "POST", "/api/v1/commands/mode", {"mode": "off"})[0] == 200
            wait_until(lambda: stored() > n, timeout_s=10, what="the Off stored", step_s=0.2)
            n = stored()
            limit = 6000 + (i * 1000) % 26000
            assert _call(emu.port, "POST", "/api/v1/commands/permanent-limit", {"limit_ma": limit})[0] == 200
            assert _call(emu.port, "POST", "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
            wait_until(lambda: stored() > n, timeout_s=20, what="the Normal stored", step_s=0.5)
            i += 1
        end = _erases(emu.port)
        text = emu.log.read_text(errors="replace")
    finally:
        emu.stop()
    user = [s for s in stores(text) if s["key"] == "User"]
    collected = [s for s in user if s["erases"]]
    erases = end["nvs"] - start["nvs"]
    writes = len(user)
    steady = None
    if len(collected) >= 2:
        first, last = user.index(collected[0]), user.index(collected[-1])
        steady = (len(collected) - 1) / (last - first)
    latencies = off_latencies(text)
    own_gc = [lat for at, lat in latencies if any(c["t0"] <= at + lat <= c["t1"] + 50 for c in collected)]
    figures = {
        "writes": writes, "nvs_erases": erases, "erases_per_write": round(erases / max(writes, 1), 5),
        "collections": len(collected), "steady_erases_per_write": steady and round(steady, 5),
        "worst_calls": max((s["calls"] for s in user), default=0),
        "worst_gc_store": max(collected, key=lambda s: s["ms"], default=None),
        "plain_store_ms_worst": max((s["ms"] for s in user if not s["erases"]), default=0),
        "off_latency_ms_worst": max((lat for _, lat in latencies), default=None),
        "off_latency_ms_own_gc": max(own_gc, default=None),
        "other_erases": end["other"] - start["other"], "otadata_erases": end["otadata"] - start["otadata"],
    }
    _summary("wear", figures)
    assert all(s["ok"] for s in user)
    assert erases == sum(s["erases"] for s in user), "an erase outside the user stores"
    # m1-config D6, from the snapshot read (a lower figure; the bounds are in the two tests named above).
    assert figures["off_latency_ms_worst"] is not None and figures["off_latency_ms_worst"] < 1000, figures
    assert collected, "no garbage collection in the run"
    assert erases * 1000 <= writes * 8, figures
    assert figures["worst_calls"] <= 18, figures
