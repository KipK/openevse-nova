"""L2: the `test-hooks` routes of firmware/esp32 (change m1-firmware-integration, task 5.2, design D13, spec
`firmware-runtime` "Test hooks never ship"), on the `test` image (esp32s3) booted in esp-emu alone, and on a release
image for the "Hook route on a release image" scenario.

What each test shows, and at which level (all L2: the emulated chip and network, never hardware):
- the control turn can be stalled and hung on request, and core 0 keeps serving HTTP while it is, in both core
  layouts (the `test` image runs the dual layout; `NOVA_L2_SINGLE_IMAGE` is the same image built with
  `force-single-core`, whose control thread runs on core 0 at priority 31, design D16);
- the two link-deadline injections reach the `stuck` branch (one log line, the turn waits for the publish
  period) and the zero-wait cap (one log line, 1 ms waits) of `control.rs`, with core 0 still answering;
- the figures of `/debug/stats`, the TRNG route, the flash churn, the config delay, the guard on every route
  and the 404 of every hook route on a release image.
The worst RAPI gap and round trip need a controller: `test_smoke_chain.py::test_scenario_rapi_figures_over_a_live_chain`.

esp-emu runs the guest at its own speed, so every duration below is read from the guest's `uptime_ms` in
`/debug/stats`, never from the host clock. Logs in `artifacts/hooks/`. Switched on by NOVA_L2_HTTP=1.
"""
import http.client
import json
import os
import re
import shutil
import sys
import time
from pathlib import Path

import pytest

from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import Emu, HOSTNAME, STATION, http_request, wait_until

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

JSON_CT = {"Content-Type": "application/json"}
HOOK_ROUTES = [
    ("POST", "/debug/stall", b'{"ms":100}'),
    ("POST", "/debug/hang", b""),
    ("POST", "/debug/panic", b""),
    ("POST", "/debug/deadline", b'{"mode":"off"}'),
    ("POST", "/debug/flash-churn", b'{"period_ms":0}'),
    ("POST", "/debug/config-delay", b'{"ms":0}'),
    ("POST", "/debug/history-hold", b'{"ms":0}'),
    ("POST", "/debug/heap-refuse", b'{"nth":0}'),
    ("POST", "/debug/rfid", b"{}"),
    ("POST", "/debug/tls", b"{}"),
    ("POST", "/debug/update-site", b"{}"),
    ("POST", "/debug/button", b'{"hold_ms":0}'),
    ("POST", "/debug/ap-window", b'{"s":300}'),
    ("POST", "/debug/network-lost", b"{}"),
    ("POST", "/debug/stats-reset", b""),
    ("GET", "/debug/stats", b""),
    ("GET", "/debug/log", b""),
    ("GET", "/debug/rng?bytes=16", b""),
]


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def chip() -> str:
    chip = os.environ.get("NOVA_L2_CHIP", "esp32s3")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    if shutil.which("esp-emu") is None:
        _missing("esp-emu not on PATH")
    if shutil.which("cargo") is None:
        _missing("cargo not on PATH (needed to run tools/nova-nvs)")
    return chip


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "hooks"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _image(env: str, what: str) -> Path:
    path = Path(os.environ.get(env, ""))
    if not path.is_file():
        _missing(f"{what} not found: {path} (set {env})")
    return path


def _boot_station(chip: str, image: Path, workdir: Path, name: str) -> Emu:
    nvs = nova_nvs_image(workdir, name, ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""])
    emu = Emu(chip, copy_with_nvs(image, workdir, name, nvs), workdir / f"{name}.log", timeout_s=600)
    try:
        wait_until(lambda: _info(emu.port) == 200, timeout_s=120, what="HTTP on the station address")
    except BaseException:
        emu.stop()
        raise
    return emu


def _info(port: int) -> int:
    return http_request(port, "GET", "/api/v1/info", host=STATION, timeout=5)[0]


def _log(emu: Emu) -> str:
    return emu.log.read_text(errors="replace") if emu.log.exists() else ""


@pytest.fixture(scope="module", params=["dual", "single"])
def unit(request, chip, workdir):
    """A unit that joined esp-emu's network, one per core layout. Tests run in file order and the last one hangs
    the control turn for good."""
    env = "NOVA_L2_IMAGE" if request.param == "dual" else "NOVA_L2_SINGLE_IMAGE"
    image = _image(env, f"the {request.param}-core test image")
    emu = _boot_station(chip, image, workdir, f"station-{request.param}")
    emu.layout = request.param
    try:
        yield emu
    finally:
        emu.stop()


def call(emu: Emu, method: str, path: str, body: dict | None = None, **kwargs):
    data = json.dumps(body).encode() if body is not None else b""
    return http_request(emu.port, method, path, host=kwargs.pop("host", STATION),
                        headers={**JSON_CT, **kwargs.pop("headers", {})} if method == "POST" else kwargs.pop("headers", None),
                        body=data, **kwargs)


def stats(emu: Emu) -> dict:
    status, headers, doc = call(emu, "GET", "/debug/stats", timeout=10)
    assert status == 200 and headers["Content-Type"] == "application/json", (status, doc)
    return doc


def ok(emu: Emu, path: str, body: dict | None = None) -> dict:
    status, _, doc = call(emu, "POST", path, body)
    assert status == 200, (path, status, doc)
    return doc


def settle(emu: Emu, *, guest_ms: int) -> dict:
    """Stats once the guest has run `guest_ms` more, sampled through core 0 (which is the point)."""
    start = stats(emu)["uptime_ms"]
    return wait_until(lambda: (lambda s: s if s["uptime_ms"] >= start + guest_ms else None)(stats(emu)),
                      timeout_s=120, what=f"{guest_ms} ms of guest time", step_s=0.3)


# --- the guard on every route -------------------------------------------------------------------------------

def test_scenario_hook_routes_go_through_the_guard(unit):
    """A foreign Host (and a foreign Origin) gets 403 `origin_rejected` on every hook route before anything else,
    a wrong method 405, an unknown `/debug/` path 404, an over-long body 413; nothing was triggered (no stall, no
    hang, no panic)."""
    before = stats(unit)
    for method, path, body in HOOK_ROUTES:
        for case in (dict(host="evil.example"), dict(host=STATION, headers={"Origin": "http://evil.example"})):
            status, _, doc = http_request(unit.port, method, path, headers={**JSON_CT, **case.get("headers", {})},
                                          host=case["host"], body=body)
            assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (method, path, case, status, doc)
    for method, path, _ in HOOK_ROUTES:
        wrong = "GET" if method == "POST" else "POST"
        status, _, doc = http_request(unit.port, wrong, path, headers=JSON_CT, host=STATION)
        assert (status, doc["error"]["code"]) == (405, "method_not_allowed"), (wrong, path, status, doc)
    status, _, doc = call(unit, "GET", "/debug/nope")
    assert (status, doc["error"]["code"]) == (404, "not_found")
    status, _, doc = http_request(unit.port, "POST", "/debug/stall", headers=JSON_CT, host=STATION, body=b" " * 2000)
    assert (status, doc["error"]["code"]) == (413, "body_too_large")
    after = stats(unit)
    assert after["hooks"]["stall_pending_ms"] == 0 and not after["hooks"]["hang"] and after["uptime_ms"] > before["uptime_ms"]


def test_scenario_hook_bodies_are_checked(unit):
    """A missing field is 400 `invalid_body`, an out-of-range one 422 `invalid_field` with its bounds, a stall over
    8000 ms is refused, and none of them takes effect."""
    for path, body in [("/debug/stall", {}), ("/debug/stall", {"ms": "soon"}), ("/debug/deadline", {"mode": "sideways"}),
                       ("/debug/flash-churn", {}), ("/debug/config-delay", {})]:
        status, _, doc = call(unit, "POST", path, body)
        assert (status, doc["error"]["code"]) == (400, "invalid_body"), (path, body, status, doc)
    for path, body, field in [("/debug/stall", {"ms": 8001}, "ms"), ("/debug/stall", {"ms": 4294967296}, "ms"),
                              ("/debug/flash-churn", {"period_ms": 5}, "period_ms"),
                              ("/debug/config-delay", {"ms": 120001}, "ms")]:
        status, _, doc = call(unit, "POST", path, body)
        assert (status, doc["error"]["code"], doc["error"]["field"]) == (422, "invalid_field", field), (path, status, doc)
    status, _, doc = call(unit, "POST", "/debug/stall", {"ms": 8001})
    assert doc["error"]["max"] == 8000
    after = stats(unit)
    assert after["hooks"]["stall_pending_ms"] == 0 and after["hooks"]["churn_period_ms"] == 0


# --- stats, rng, log ------------------------------------------------------------------------------------------

def test_scenario_stats_report_every_figure(unit):
    """`/debug/stats`: every figure of design D13 is present and plausible: the control stack high-water stays
    under 50 % of its window (D14), the heap has room and a low-water mark, the control turn counts turns, and the
    Slots::run / Applier::run worst times are the ones `control.rs` measures (0 here: no command was run).
    `snapshot_age_worst_ms` fills as `/api/v1/state` is served."""
    doc = stats(unit)
    for key in ("uptime_ms", "rapi", "control", "snapshot_age_worst_ms", "stack", "heap", "flash", "ws", "hooks"):
        assert key in doc, (key, doc)
    assert {"gap_worst_ms", "round_trip_worst_ms"} <= doc["rapi"].keys()
    assert {"turns", "slots_run_worst_us", "applier_run_worst_us", "stuck_turns", "zero_wait_caps"} <= doc["control"].keys()
    assert doc["control"]["turns"] > 0 and doc["control"]["stuck_turns"] == 0 and doc["control"]["zero_wait_caps"] == 0
    stack = doc["stack"]
    assert 0 < stack["main_used"] < stack["main_total"]
    assert 0 < stack["control_used"] * 2 < stack["control_total"], stack  # D14: high-water <= 50 %
    heap = doc["heap"]
    assert 0 < heap["min_free"] <= heap["free"] and heap["used"] > 0, heap
    # The state document is served from the snapshot core 1 published: its age at serve time is recorded.
    wait_until(lambda: http_request(unit.port, "GET", "/api/v1/state", host=STATION)[0] == 200, timeout_s=30,
               what="the first state snapshot")
    served = stats(unit)
    assert 0 <= served["snapshot_age_worst_ms"] < 5000, served
    # Reset zeroes the worst figures and leaves the counters of the live hooks alone.
    ok(unit, "/debug/stats-reset")
    after = stats(unit)
    assert after["snapshot_age_worst_ms"] <= served["snapshot_age_worst_ms"] and after["flash"]["worst_op_us"] == 0


def test_scenario_rng_route_returns_raw_trng_bytes(unit):
    """`/debug/rng?bytes=N` returns exactly N raw bytes as `application/octet-stream`; two draws differ and are
    not constant; a count outside 1..=1024 is 422, none is 400."""
    def draw(n: int) -> bytes:
        conn = http.client.HTTPConnection("127.0.0.1", unit.port, timeout=10)
        try:
            conn.putrequest("GET", f"/debug/rng?bytes={n}", skip_host=True, skip_accept_encoding=True)
            conn.putheader("Host", STATION)
            conn.endheaders()
            response = conn.getresponse()
            body = response.read()
            assert response.status == 200 and response.getheader("Content-Type") == "application/octet-stream"
            return body
        finally:
            conn.close()
    first, second = draw(1024), draw(1024)
    assert len(first) == len(second) == 1024 and first != second
    assert len(set(first)) > 200, "1024 random bytes cover most byte values"
    assert len(draw(1)) == 1
    for query, status_wanted in [("bytes=0", 422), ("bytes=1025", 422), ("bytes=99999999999", 422), ("", 400), ("bytes=x", 400)]:
        status, _, doc = call(unit, "GET", f"/debug/rng?{query}")
        assert (status, doc["error"]["code"]) == (status_wanted, "invalid_field" if status_wanted == 422 else "invalid_body")


# A ring line is the logger's record: `<ms> <LEVEL> <target>: <message>` (tests/golden/log2rapi.py reads it).
RING_LINE = re.compile(r"^ *\d+ (ERROR|WARN |INFO |DEBUG|TRACE) +[A-Za-z0-9_:]+: ")
# Targets that are Nova's own (m1-debug-console design D3); every other crate reaches the ring at Warn and above.
NOVA_ROOTS = {"nova_esp32", "rapi", "evse_core", "api", "config", "nvs_map", "console"}


def read_ring(emu: Emu, after: int | None = None) -> tuple[dict, list[str]]:
    """One page of `/debug/log` (the whole lines it holds from `after`, or from the oldest) and its lines."""
    status, headers, doc = call(emu, "GET", "/debug/log" + ("" if after is None else f"?after={after}"))
    assert status == 200 and headers["Content-Type"] == "application/json", (status, doc)
    assert set(doc) == {"boot", "next", "dropped", "restarted", "text"}, doc
    assert doc["text"] == "" or doc["text"].endswith("\n"), "a page holds whole lines only"
    return doc, doc["text"].splitlines()


def test_scenario_log_route_serves_the_console_ring(unit):
    """`/debug/log` is the console ring of m1-debug-console task 4.1 (design D3): whole lines of the logger's
    records, one record per line, Nova's targets and `rapi:` frame lines in it, and the `Info` records of the radio
    and network stacks (which the console output still carries) not. Read on with `after=<next>`."""
    doc, lines = read_ring(unit)
    assert lines and doc["restarted"] is True and doc["dropped"] == 0, doc
    assert all(RING_LINE.match(line) and line.isascii() and line.isprintable() for line in lines), lines
    # The filter: no `Info` or lower record of a foreign crate, and the same record kinds are in the console output.
    for line in lines:
        level, target = RING_LINE.match(line).group(1).strip(), line.split()[2].rstrip(":")
        assert level in ("ERROR", "WARN") or target.split("::")[0] in NOVA_ROOTS, line
    assert any(line.split()[2].startswith("nova_esp32::") for line in lines), lines
    console = _log(unit)
    foreign_info = re.findall(r"^ *\d+ INFO +((?:esp_radio|embassy_net)\S*): ", console, re.M)
    assert foreign_info, "the console output has no Info record of esp-radio or embassy-net: the filter is not exercised"
    assert not [l for l in lines if re.match(r"^ *\d+ INFO +(esp_radio|embassy_net)", l)], lines
    # The ring's older lines are the console's lines (the ring has no `\r\n`; the newest ones may not be captured yet).
    console_lines = {c.rstrip("\r") for c in console.splitlines()}
    assert all(line in console_lines for line in lines[:15]), [l for l in lines[:15] if l not in console_lines]
    # Reading on from `next`: the same boot is not a restart and nothing was dropped in between.
    doc2, lines2 = read_ring(unit, doc["next"])
    assert doc2["restarted"] is False and doc2["dropped"] == 0 and doc2["next"] >= doc["next"], doc2
    assert all(RING_LINE.match(line) for line in lines2), lines2
    # A cursor beyond the head (and one that is not a line start) reads as a restart from the oldest line.
    beyond, _ = read_ring(unit, 4294967295)
    assert beyond["restarted"] is True, beyond


def test_scenario_rapi_frame_lines_are_in_the_ring(unit):
    """The `rapi:` lines of the link (`rapi_link::log_raw`, target `rapi`) are stored unchanged: `log2rapi.py` turns
    the ring's lines into the frames Nova wrote (m1-debug-console task 4.5 reads them by the logger prefix)."""
    sys.path.insert(0, str(Path(__file__).parents[1] / "golden"))
    import log2rapi

    def frames():
        _, lines = read_ring(unit)
        return list(log2rapi.convert(lines))
    found = wait_until(frames, timeout_s=60, what="a rapi: frame line in the ring")
    assert found[0][1] == ">" and found[0][2].startswith(b"$GV ") and found[0][2].endswith(b"\r"), found


def test_scenario_log_route_refuses_a_bad_cursor(unit):
    for query in ("after=", "after=x", "after=-1", "since=4", "after=1&after=2"):
        status, _, doc = call(unit, "GET", f"/debug/log?{query}")
        assert (status, doc["error"]["code"]) == (400, "invalid_body"), (query, status, doc)


# --- flash churn, config delay --------------------------------------------------------------------------------

def test_scenario_flash_churn_erases_the_scratch_sector(unit):
    """The `config` task erases the last sector of the unused `spiffs` partition every period, through the one
    flash owner; errors stay 0, the longest flash operation is recorded, the unit keeps answering, and a period of
    0 stops it."""
    ok(unit, "/debug/stats-reset")
    started = stats(unit)
    ok(unit, "/debug/flash-churn", {"period_ms": 100})
    try:
        after = settle(unit, guest_ms=4000)
    finally:
        ok(unit, "/debug/flash-churn", {"period_ms": 0})
    erased = after["flash"]["churn_erases"] - started["flash"]["churn_erases"]
    assert erased >= 10, after
    assert after["flash"]["churn_errors"] == 0 and after["flash"]["worst_op_us"] > 0, after
    # The last sector of `spiffs` (0x3D0000 + 0x20000 in partitions/min_spiffs.csv), not `nvs` or `coredump`.
    assert "hooks: flash churn erases the sector at 0x3ef000" in _log(unit)
    stopped = settle(unit, guest_ms=300)["flash"]["churn_erases"]
    assert settle(unit, guest_ms=2000)["flash"]["churn_erases"] == stopped, "the churn went on after period 0"
    assert _info(unit.port) == 200


def test_scenario_config_delay_slows_the_snapshot_observation(unit):
    """With `config-delay` the `config` task observes a new snapshot only after the delay: over the same guest time
    it observes about a quarter as many (500 ms publishes, 2000 ms delay)."""
    def observations(guest_ms: int) -> int:
        first = stats(unit)
        last = settle(unit, guest_ms=guest_ms)
        return last["hooks"]["config_observations"] - first["hooks"]["config_observations"]
    normal = observations(6000)
    ok(unit, "/debug/config-delay", {"ms": 2000})
    try:
        delayed = observations(6000)
    finally:
        ok(unit, "/debug/config-delay", {"ms": 0})
    assert normal >= 8, normal
    assert delayed * 2 <= normal, (normal, delayed)


# --- stall, deadlines ----------------------------------------------------------------------------------------

def test_scenario_stall_blocks_the_control_turn_and_core_0_keeps_serving(unit):
    """A 3000 ms stall: the turn counter stands still for its whole length while core 0 answers `/debug/stats` and
    `/api/v1/info` (it is the HTTP task that reads the counter), the snapshot served during it is older than 2 s
    (recorded in `snapshot_age_worst_ms`), and the turns resume after. Same in both core layouts. The 8000 ms stall
    (the longest the route takes) does not restart the unit (task 6.1, design D9): the watchdog is fed throughout,
    no supervisor line, no new boot, and the guest's uptime goes on."""
    console_from = len(_log(unit))
    ok(unit, "/debug/stats-reset")
    base = stats(unit)
    ok(unit, "/debug/stall", {"ms": 3000})
    # The stall begins when the control turn wakes (a core-1 wake is raised by the route).
    during = []
    t0 = base["uptime_ms"]
    wait_until(lambda: during.append(stats(unit)) or during[-1]["uptime_ms"] >= t0 + 5000, timeout_s=180,
               what="5 s of guest time", step_s=0.2)
    assert _info(unit.port) == 200
    # Every sample strictly inside the stall shows the same turn count.
    frozen = [s["control"]["turns"] for s in during if t0 + 800 <= s["uptime_ms"] <= t0 + 2800]
    assert len(frozen) >= 2 and len(set(frozen)) == 1, (frozen, [(s["uptime_ms"], s["control"]["turns"]) for s in during])
    assert during[-1]["control"]["turns"] > frozen[0], "the control turn did not resume after the stall"
    # A state document served in the middle of a stall is built from a snapshot published before it began:
    # its age at serve time is recorded. The longest stall (8000 ms) keeps the request inside it however long
    # the host takes to send it.
    ok(unit, "/debug/stall", {"ms": 8000})
    settle(unit, guest_ms=3000)
    status, _, doc = http_request(unit.port, "GET", "/api/v1/state", host=STATION)
    assert status == 200, (status, doc)
    assert stats(unit)["snapshot_age_worst_ms"] >= 2000, "no stale snapshot was served during the stall"
    turns = stats(unit)["control"]["turns"]
    wait_until(lambda: stats(unit)["control"]["turns"] > turns, timeout_s=120, what="the control turn after the stall")
    settle(unit, guest_ms=8000)  # past the time a watchdog reset would have come (10 s + 5 s from the stall)
    console = _log(unit)[console_from:]
    assert console.count("control: stall over") == 2, "a stall did not end"
    assert "watchdog: no control turn" not in console and BANNER not in console, "a stall restarted the unit"
    assert stats(unit)["uptime_ms"] >= base["uptime_ms"] + 15_000


def _count(emu: Emu, text: str) -> int:
    return _log(emu).count(text)


def test_scenario_injected_deadline_never_consumed_is_left_to_the_publish_period(unit):
    """A link deadline injected in the past that no tick consumes (`fixed`): the turn logs it once, counts the
    turns it held it out of the wait, waits for the publish period instead of spinning (turns keep coming at about
    the publish rate, not thousands per second) and core 0 keeps answering. `off` restores the normal wait."""
    base = stats(unit)
    ok(unit, "/debug/deadline", {"mode": "fixed"})
    try:
        after = settle(unit, guest_ms=4000)
    finally:
        ok(unit, "/debug/deadline", {"mode": "off"})
    assert after["control"]["stuck_turns"] >= 1, after
    assert _count(unit, "control: link deadline") == 1 and "not consumed by the tick" in _log(unit)
    turns = after["control"]["turns"] - base["control"]["turns"]
    guest_s = (after["uptime_ms"] - base["uptime_ms"]) / 1000
    # The publish period is 500 ms (2 turns a second); a spin would be thousands.
    assert 0.5 * guest_s <= turns <= 4 * guest_s + 2, f"{turns} turns in {guest_s} s of guest time"
    assert _info(unit.port) == 200
    settled = settle(unit, guest_ms=1500)
    assert settle(unit, guest_ms=1500)["control"]["stuck_turns"] == settled["control"]["stuck_turns"]


def test_scenario_injected_deadline_that_follows_the_clock_hits_the_zero_wait_cap(unit):
    """A deadline that moves with the clock (`moving`) is not caught by the `stuck` detector: the zero-wait cap
    (8 turns in a row, then a 1 ms wait) holds, is logged once, and core 0 keeps serving HTTP while the control
    turn never runs more than 9 turns between two waits."""
    base = stats(unit)
    ok(unit, "/debug/deadline", {"mode": "moving"})
    try:
        after = settle(unit, guest_ms=3000)
        assert _info(unit.port) == 200 and wait_until(lambda: stats(unit), timeout_s=20, what="stats under the spin")
    finally:
        ok(unit, "/debug/deadline", {"mode": "off"})
    caps = after["control"]["zero_wait_caps"] - base["control"]["zero_wait_caps"]
    assert caps >= 10, after
    assert _count(unit, "control: 8 zero-wait turns in a row, waiting 1 ms") == 1
    # Never more than 8 zero-wait turns in a row: 9 turns per cap event (8 and the one that waits), and
    # nothing in between that is not counted.
    turns = after["control"]["turns"] - base["control"]["turns"]
    assert turns <= 10 * caps + 20, f"{turns} turns for {caps} cap events: the cap does not bound the spin"
    settled = settle(unit, guest_ms=1000)
    assert settle(unit, guest_ms=1500)["control"]["zero_wait_caps"] == settled["control"]["zero_wait_caps"]


BANNER = "nova-esp32 "
_HANG = re.compile(r"(\d+) +WARN +\S+: control: test hook, hanging")
_UNFED = re.compile(r"(\d+) +WARN +\S+: watchdog: no control turn for (\d+) ms, not fed for (\d+) ms")
_RESET_CAUSE = re.compile(r"reset cause: (\d+) ")  # 3 software (restart, panic), 7 TIMG0 watchdog
WATCHDOG_TIMEOUT_MS = 5000


CORE1_LINE = re.compile(
    r"^\s*(\d+) INFO\s+nova_esp32::stack: STACK (core1|control thread) high-water: (\d+) of (\d+) bytes, turns (\d+)",
    re.M)


def core1_samples(text: str) -> list[tuple[int, str, int, int, int]]:
    """The 10 s `STACK core1|control thread high-water ..., turns N` lines of `text`: (ms, which, used, window, turns)."""
    return [(int(t), w, int(u), int(win), int(n)) for t, w, u, win, n in CORE1_LINE.findall(text)]


def assert_core1_headroom_and_progress(text: str, layout: str) -> None:
    """Task 3.3 (design D14): in the console `text`, at least two periodic control-stack lines (10 s apart in guest
    time), the high-water of every one at most 50 % of the painted window, and the progress counter (`CORE1_ALIVE`)
    strictly rising from one line to the next. The window is 7,936 B on core 1 (the 8 KB stack of the dual layout)
    and 11,776 B on the single-core control thread (12 KB, D16), so the bound applied is 50 % of the window: 3,968 B
    and 5,888 B, which is tighter than 50 % of the raw 8,192 B and 12,288 B stacks. `layout` is `dual` or `single`."""
    samples = core1_samples(text)
    assert len(samples) >= 2, f"fewer than two control-stack lines: {samples}"
    which = "core1" if layout == "dual" else "control thread"
    for ms, name, used, window, _ in samples:
        assert name == which, (layout, samples)
        assert 0 < used and used * 2 <= window, f"control stack high-water {used} of {window} B at {ms} ms"
    turns = [n for *_, n in samples]
    assert all(b > a for a, b in zip(turns, turns[1:])), f"the core-1 progress counter did not advance: {samples}"
    assert all(b[0] - a[0] >= 9_000 for a, b in zip(samples, samples[1:])), f"lines are not 10 s apart: {samples}"


def assert_watchdog_restart(text: str) -> dict:
    """Task 6.1 (design D9, spec "Control core hangs"): in `text` (the console from before a `/debug/hang`), the
    supervisor stopped feeding the TIMG0 watchdog once the control turn had made no progress for 10 s, the watchdog
    reset the unit 5 s after the last feed (no software reset: the next boot logs the watchdog as its reset cause),
    and the reset came within 15 s of the hang. All guest time: the supervisor's lines say how long the watchdog has
    gone unfed, so the reset's time is the last line's time minus that, plus the timeout. Returns the figures."""
    hang = _HANG.search(text)
    assert hang, "no hang line"
    hang_ms = int(hang.group(1))
    reboot = text.find(BANNER, hang.end())
    assert reboot > 0, "no restart after the hang"
    lines = [(int(m.group(1)), int(m.group(2)), int(m.group(3))) for m in _UNFED.finditer(text, hang.end(), reboot)]
    assert lines, "the supervisor never stopped feeding the watchdog"
    first_ms, first_stalled, _ = lines[0]
    last_ms, _, last_unfed = lines[-1]
    reset_ms = last_ms - last_unfed + WATCHDOG_TIMEOUT_MS
    figures = {"hang_ms": hang_ms, "unfed_lines": len(lines), "feed_stopped_after_ms": first_ms - hang_ms,
               "last_unfed_ms": last_unfed, "reset_after_ms": reset_ms - hang_ms}
    print(f"watchdog restart: {figures}")
    assert 10_000 <= first_stalled <= 11_000 and first_ms - hang_ms <= 11_000, lines
    # The reset came between the last line and the next tick (about 1 s later): the timeout is 5 s, not more.
    assert WATCHDOG_TIMEOUT_MS - 1200 <= last_unfed < WATCHDOG_TIMEOUT_MS, lines
    assert reset_ms - hang_ms <= 15_000, figures
    cause = _RESET_CAUSE.search(text, reboot)
    assert cause and cause.group(1) == "7", f"reset cause after the hang: {cause and cause.group(1)}"
    return figures


def test_scenario_control_core_hangs(unit):
    """`hang`: the control turn never runs again (the turn counter stops) while core 0 goes on answering, then the
    TIMG0 watchdog restarts the unit within 15 s of the hang (`assert_watchdog_restart`, task 6.1) and it serves
    again. Same in both core layouts: the hang is an await, so in the single layout it does not starve core 0
    either, and the 10 s rule applies there too (a spinning control thread would starve the feed: 5 s, L3).
    Last test of the module that uses the station unit."""
    console_from = len(_log(unit))
    ok(unit, "/debug/hang")
    wait_until(lambda: stats(unit)["hooks"]["hang"], timeout_s=20, what="the hang to be requested")
    settle(unit, guest_ms=1500)  # let the turn in progress end
    first = stats(unit)
    last = settle(unit, guest_ms=4000)
    assert last["control"]["turns"] == first["control"]["turns"], (first["control"], last["control"])
    assert _info(unit.port) == 200
    wait_until(lambda: BANNER in _log(unit)[console_from:], timeout_s=120, what="the watchdog restart")
    wait_until(lambda: _info(unit.port) == 200, timeout_s=120, what="HTTP after the restart")
    assert_watchdog_restart(_log(unit)[console_from:])


# --- panic -----------------------------------------------------------------------------------------------------

@pytest.mark.parametrize("layout", ["dual", "single"])
def test_scenario_panic(chip, workdir, layout):
    """Spec "Panic" (task 6.2): a panic in the HTTP task and one on the control turn each reset the unit
    (`custom_halt` → `software_reset`), without a power cycle: the boot banner appears again, the next boot logs a
    software reset as its cause (not the watchdog), and the HTTP server answers again. In both core layouts: in the
    single one the control turn panics in its own thread on core 0 (design D16)."""
    env = "NOVA_L2_IMAGE" if layout == "dual" else "NOVA_L2_SINGLE_IMAGE"
    emu = _boot_station(chip, _image(env, f"the {layout}-core test image"), workdir, f"panic-{layout}")
    try:
        for where in (None, {"on": "control"}):
            banners = _count(emu, BANNER)
            console_from = len(_log(emu))
            try:
                call(emu, "POST", "/debug/panic", where, timeout=10)
            except (OSError, http.client.HTTPException):
                pass  # the panic in the HTTP task takes the answer with it
            wait_until(lambda: _count(emu, BANNER) > banners, timeout_s=120, what="the unit to reboot")
            wait_until(lambda: _info(emu.port) == 200, timeout_s=120, what="HTTP after the reboot")
            console = _log(emu)[console_from:]
            cause = _RESET_CAUSE.search(console, console.find(BANNER))
            assert cause and cause.group(1) == "3", (where, cause and cause.group(1))
            assert "watchdog: no control turn" not in console, where
    finally:
        emu.stop()


# --- release image -----------------------------------------------------------------------------------------------

def test_scenario_hook_route_on_a_release_image(chip, workdir):
    """Spec "Hook route on a release image": on a release image run under esp-emu every hook route answers 404
    `not_found` (the API guard still runs first: a foreign Host is 403), and the unit works otherwise."""
    emu = _boot_station(chip, _image("NOVA_L2_RELEASE_IMAGE", "the release image"), workdir, "release")
    try:
        for method, path, body in HOOK_ROUTES:
            status, _, doc = http_request(emu.port, method, path, headers=JSON_CT, host=STATION, body=body)
            assert (status, doc["error"]["code"]) == (404, "not_found"), (method, path, status, doc)
            status, _, doc = http_request(emu.port, method, path, headers=JSON_CT, host="evil.example", body=body)
            assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (method, path, status, doc)
        assert _info(emu.port) == 200
        text = _log(emu)
        assert "hooks:" not in text, "a release image logged a hook line"
    finally:
        emu.stop()
