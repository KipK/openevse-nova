"""L2: the user command path of firmware/esp32 (change m1-firmware-integration, task 5.3, design D5, D3, D4 step
3; spec `firmware-runtime` "User commands are answered from the charging core or not at all": "Prompt reply",
"Stalled control loop", "Cancelled requests"; carry-over of task 2.6, spec `config-storage` "Commands on corrupted
storage").

Same chain as test_http.py: esp-emu alone (no relay, no simulator, so the RAPI link stays down: the charger still
takes mode and pause commands, which is what these scenarios need), the host reaching the guest's port 80 through
`hostfwd`. The control loop is stalled with the `test-hooks` route `POST /debug/stall {"ms": n}` (design D13; the
core-1 turn awaits n ms at its step 9, so it publishes, applies and answers nothing meanwhile).

What this proves is the emulated chain only: the cross-core wake latency on real silicon and the classic ESP32
(single-core layout on chips older than v3.0) are not covered here (task 5.4 measures the wake at L2; hardware is
L3). Switched on by NOVA_L2_HTTP=1, esp32s3 only (as test_http.py). Logs in `artifacts/commands/`.
"""
import http.client
import json
import os
import shutil
import statistics
import threading
import time
from pathlib import Path

import pytest

import nvs_support as nv
from nvs_support import copy_with_nvs, nova_nvs_image
from test_boot_state import _corrupted_image, _nvs_bytes
from test_http import AP_ADDRESS, DEFAULT_AP_PSK, STATION, Emu, _info_ok, http_request, http_request_retry, wait_until

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

JSON = {"Content-Type": "application/json"}
MODE = "/api/v1/commands/mode"
PAUSE = "/api/v1/commands/pause"
PERMANENT_LIMIT = "/api/v1/commands/permanent-limit"
# api::queue::REPLY_TIMEOUT_MS: a command not answered by then is answered 504.
REPLY_TIMEOUT_S = 1.0
# api::queue::SLOTS: the commands that wait for an answer at the same time. The last free one takes only a stop
# (mode Off, pause).
SLOTS = 5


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
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    return chip


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "commands"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _state(port: int, host: str = STATION) -> dict | None:
    status, _, doc = http_request(port, "GET", "/api/v1/state", host=host)
    return doc if status == 200 else None


@pytest.fixture(scope="module")
def unit(image, chip, workdir):
    """A unit on esp-emu's network (the `l2` fixture), answering HTTP, with its first snapshot published."""
    nvs = nova_nvs_image(workdir, "station", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", ""])
    flash = copy_with_nvs(image, workdir, "station", nvs)
    emu = Emu(chip, flash, workdir / "station.log")
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=90, what="HTTP on the station address")
        wait_until(lambda: _state(emu.port), timeout_s=30, what="the first state snapshot")
        yield emu
    finally:
        text = emu.stop()
        # Every stall the tests asked for ran on core 1 and ended (the 504s below are not a dead loop).
        assert text.count("control: stalling") == text.count("control: stall over"), "a stall never ended"


def _warm(port: int, host: str, timeout: float) -> http.client.HTTPConnection:
    """A connection the guest has accepted and serves: proven with a `GET /api/v1/info`, kept alive (the next
    request must follow within the 1 s idle bound). esp-emu's `hostfwd` sometimes takes about a second to carry a
    new connection into the guest (a SYN retransmission), which says nothing about the command path, so command
    timings start on such a connection."""
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    conn.request("GET", "/api/v1/info", headers={"Host": host})
    warm = conn.getresponse()
    warm.read()
    assert warm.status == 200, warm.status
    return conn


def command(port: int, path: str, body: bytes, *, host: str = STATION, timeout: float = 10.0):
    """POST one command; returns (status, JSON body, seconds from the request sent to the whole answer read)."""
    conn = _warm(port, host, timeout)
    try:
        started = time.monotonic()
        conn.request("POST", path, body=body, headers={"Host": host, **JSON})
        response = conn.getresponse()
        raw = response.read()
        took = time.monotonic() - started
        return response.status, json.loads(raw) if raw else None, took
    finally:
        conn.close()


def stall(port: int, ms: int) -> float:
    """Stall the control loop for `ms`; returns the monotonic time the stall was asked for."""
    status, _, doc = http_request(port, "POST", "/debug/stall", headers=JSON, body=f'{{"ms": {ms}}}'.encode())
    assert status == 200, (status, doc)
    asked = time.monotonic()
    time.sleep(0.2)  # the turn wakes on CORE1_WAKE and enters the stall at its step 9
    return asked


def _set_mode_normal(port: int) -> int:
    status, doc, _ = command(port, MODE, b'{"mode": "normal"}')
    assert status == 200, doc
    return doc["settings_rev"]


def test_scenario_prompt_reply(unit):
    """With the charging core running, a pause command is answered as soon as core 1 has applied it, not after the
    1000 ms reply window: of 20 answers timed on the host, the median is under 250 ms and 18 come under 800 ms (the
    host-side figures include esp-emu's own pauses on a loaded machine; the device-side figures are in
    test_scenario_wake_latency_over_1000_commands). And the state served right after a 200 already shows the change: core 1 publishes before it
    wakes the handler (design D4 step 3)."""
    port = unit.port
    elapsed = []
    for _ in range(20):
        status, doc, took = command(port, PAUSE, b"{}")
        assert status == 200 and isinstance(doc["settings_rev"], int), (status, doc)
        elapsed.append(took)
    print(f"pause answers: median {statistics.median(elapsed) * 1000:.0f} ms, max {max(elapsed) * 1000:.0f} ms")
    assert statistics.median(elapsed) < 0.25, f"median pause answer {statistics.median(elapsed):.3f} s: {elapsed}"
    assert sum(t < 0.8 * REPLY_TIMEOUT_S for t in elapsed) >= 18, f"pause answers near the 1000 ms window: {elapsed}"

    for mode in ("off", "normal"):
        status, doc, _ = command(port, MODE, f'{{"mode": "{mode}"}}'.encode())
        assert status == 200, (mode, status, doc)
        state = _state(port)
        assert state["mode"] == mode and state["settings_rev"] == doc["settings_rev"], (mode, doc, state)


COMMAND_COUNT = 1000
# Task 5.4 bounds on the device-side figures of `/debug/stats` (microseconds of the guest clock). A bound on a
# percentile, not on the maximum: one slow command is the emulator's host (a descheduled esp-emu process), not
# the wake. The answer bound sits far below the 1000 ms reply window and the wake bound at the design's 50 ms
# (design D5), both with a wide margin over the measured figures (D5 "As built, task 5.4"), so a loaded CI host
# does not trip them but a lost or late wake (answers at the deadline, p99 near 1 s) does.
WAKE_P99_BOUND_US = 50_000
ANSWER_P99_BOUND_US = 250_000


def test_scenario_wake_latency_over_1000_commands(unit, workdir):
    """Task 5.4: 1000 pause commands over one kept-alive connection (a new one only when the guest closes it),
    each answered 200. The unit times them on its own clock (`test-hooks` counters, `GET /debug/stats`, design
    D13): submit to answer, core-1 apply to core-0 wake, and core-1 signal to core-0 wake. Every answer comes from
    its own wake (none at the deadline), the 99th percentile of the wake stays under 50 ms and that of the whole
    answer under 250 ms. Figures are esp32s3 under esp-emu: indicative (the host schedules both emulated cores);
    classic-chip figures are L3. The figures are printed and written to artifacts/commands/wake-latency.json."""
    port = unit.port
    status, _, doc = http_request(port, "POST", "/debug/stats-reset")
    assert status == 200, (status, doc)

    conn = _warm(port, STATION, 10.0)
    reconnects = 0
    try:
        for i in range(COMMAND_COUNT):
            for _attempt in range(3):
                try:
                    conn.request("POST", PAUSE, body=b"{}", headers={"Host": STATION, **JSON})
                    response = conn.getresponse()
                    raw = response.read()
                    break
                except (ConnectionError, http.client.HTTPException):
                    conn.close()
                    reconnects += 1
                    conn = _warm(port, STATION, 10.0)
            else:
                pytest.fail(f"command {i}: no answer after 3 connections")
            assert response.status == 200, (i, response.status, raw)
    finally:
        conn.close()

    status, _, stats = http_request(port, "GET", "/debug/stats")
    assert status == 200, (status, stats)
    figures = stats["commands"]
    figures["reconnects"] = reconnects
    (workdir / "wake-latency.json").write_text(json.dumps(figures, indent=2))
    print("command path figures:", json.dumps(figures))
    assert figures["woken"] == COMMAND_COUNT and figures["at_deadline"] == 0, figures
    wake, apply, answer = figures["signal_to_wake_us"], figures["apply_to_wake_us"], figures["submit_to_answer_us"]
    assert wake["p50"] <= wake["p99"] <= wake["max"], figures
    assert wake["p99"] <= apply["p99"] <= WAKE_P99_BOUND_US, figures
    assert answer["p99"] <= ANSWER_P99_BOUND_US, figures


def test_scenario_stalled_control_loop(unit):
    """The control loop stalled for 3 s and a mode command meanwhile: the answer is 504 `outcome_unknown` at the
    1000 ms reply window, and once the loop resumes (it applies the next command) the mode is unchanged, then and a
    while later: the 504 command was never applied."""
    port = unit.port
    rev = _set_mode_normal(port)
    asked = stall(port, 3000)
    status, doc, took = command(port, MODE, b'{"mode": "off"}')
    assert (status, doc["error"]["code"]) == (504, "outcome_unknown"), (status, doc)
    assert REPLY_TIMEOUT_S - 0.1 <= took <= REPLY_TIMEOUT_S + 1.5, f"504 after {took:.3f} s"
    assert time.monotonic() - asked < 3.0, "the 504 must come while the loop is still stalled"

    time.sleep(max(0.0, asked + 3.5 - time.monotonic()))
    # The loop runs again: a command is applied and answered...
    status, doc, _ = command(port, PAUSE, b"{}")
    assert status == 200, (status, doc)
    # ...and the Off that was answered 504 changed nothing, now or later.
    for _ in range(2):
        state = _state(port)
        assert state["mode"] == "normal" and state["settings_rev"] == rev, state
        time.sleep(1.0)


def _send_and_hold(port: int, body: bytes) -> http.client.HTTPConnection:
    """A mode command on a connection the guest serves, left waiting for its answer."""
    conn = _warm(port, STATION, 5.0)
    conn.request("POST", MODE, body=body, headers={"Host": STATION, **JSON})
    return conn


def test_scenario_cancelled_requests(unit):
    """One command request per slot (mode Off) sent while the loop is stalled, their clients gone before any answer:
    the reply slots and the channel free themselves, so a later command is accepted and answered normally, every slot
    serves again at once, and none of the cancelled commands was applied.
    On the way, the refusals without queuing (spec: 503 `busy`): a limit while only the last slot is free, a stop
    while none is (every handler still waiting), then, past their deadline but still stalled, a full command channel
    (the dropped commands still queued)."""
    port = unit.port
    rev = _set_mode_normal(port)
    asked = stall(port, 6000)
    held = [_send_and_hold(port, b'{"mode": "off"}') for _ in range(SLOTS - 1)]
    try:
        time.sleep(0.1)
        status, doc, _ = command(port, PERMANENT_LIMIT, b'{"limit_ma": 10000}')
        assert (status, doc["error"]["code"]) == (503, "busy"), ("the last slot is for a stop", status, doc)
        held.append(_send_and_hold(port, b'{"mode": "off"}'))
        last_sent = time.monotonic()
        time.sleep(0.1)
        status, doc, _ = command(port, PAUSE, b"{}")
        assert (status, doc["error"]["code"]) == (503, "busy"), ("no free slot: nothing queued", status, doc)
    finally:
        for conn in held:
            conn.close()  # the clients go away before their answers (due at 1000 ms)
    # Past every deadline (each 1000 ms after its request), well before the stall ends.
    time.sleep(max(0.0, last_sent + REPLY_TIMEOUT_S + 0.5 - time.monotonic()))
    assert time.monotonic() - asked < 4.5, "the held requests took too long to send"
    status, doc, _ = command(port, PAUSE, b"{}")
    assert (status, doc["error"]["code"]) == (503, "busy"), ("channel full: nothing queued", status, doc)

    time.sleep(max(0.0, asked + 6.5 - time.monotonic()))
    status, doc, _ = command(port, PAUSE, b"{}")
    assert status == 200, ("later command", status, doc)

    # Every slot serves again: as many commands at once, all answered 200.
    results = []

    def one():
        results.append(command(port, PAUSE, b"{}"))

    threads = [threading.Thread(target=one) for _ in range(SLOTS)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert [r[0] for r in results] == [200] * SLOTS, results

    state = _state(port)
    assert state["mode"] == "normal" and state["settings_rev"] == rev, ("a cancelled Off was applied", state)


def test_scenario_commands_on_corrupted_storage(image, chip, workdir):
    """Task 2.6 carry-over, spec `config-storage` "Commands on corrupted storage", over HTTP: on the corrupted image
    of test_boot_state.py (every record unreadable, storage read-only, so no network is stored and the access point
    runs with the default password) mode commands apply and are answered 200, the state then shows the mode and the
    `settings_not_saved` warning (the refused write is retried every second), and the `nvs` bytes the running
    machine holds are those of the image, byte for byte (esp-emu `read-region`)."""
    flash = _corrupted_image(image, workdir, "corrupted-commands")
    before = _nvs_bytes(flash)
    offset, size = nv.nvs_row()
    emu = Emu(chip, flash, workdir / "corrupted.log", ap_password=DEFAULT_AP_PSK, timeout_s=240, control=True)
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")

        def state():
            status, _, doc = http_request_retry(emu.port, "GET", "/api/v1/state", host=AP_ADDRESS)
            return doc if status == 200 else None

        booted = wait_until(state, timeout_s=30, what="the first state snapshot")
        assert booted["mode"] == "off", booted  # m1-config D4: an unreadable user record boots Off

        revs = []
        for mode in ("normal", "off"):
            status, _, doc = http_request_retry(emu.port, "POST", MODE, host=AP_ADDRESS, headers=JSON,
                                                body=f'{{"mode": "{mode}"}}'.encode())
            assert status == 200, (mode, status, doc)
            revs.append(doc["settings_rev"])
            shown = state()
            assert shown["mode"] == mode and shown["settings_rev"] == doc["settings_rev"], (mode, shown)
        assert revs[1] > revs[0] > booted["settings_rev"], (booted["settings_rev"], revs)

        # The write of the Off is refused by the read-only map and reported failed: the warning shows.
        warned = wait_until(lambda: (lambda d: d if d and "settings_not_saved" in d["warnings"] else None)(state()),
                            timeout_s=10, what="the settings_not_saved warning")
        assert warned["mode"] == "off", warned
        time.sleep(3)  # a few of the once-a-second retries
        after = emu.read_region(offset, size, workdir / "corrupted-nvs-after.bin")
    finally:
        text = emu.stop()
    assert after == before, "the nvs partition changed on a corrupted unit"
    assert "config: UserStored" not in text, "a write was reported stored on a corrupted unit"
    assert "config: UserFailed" in text
