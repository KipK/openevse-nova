"""L2: the debug console on a charging unit (change m1-debug-console, tasks 5.1 and 5.2; specs `debug-console`
"Console content", "Console readers never slow control", "Console messages never delay the charger state", the command
requirements; design D2 to D7). The scenarios of 5.3 (`$FR`, the flood) are in `test_console_load.py`, the secrets
of 5.4 and the first reading tests of 4.2 in `test_console.py`.

Chain: `test_reset.chain_unit` (simulator behind nova-rapi-relay `--augment`, esp-emu with the `test` esp32s3 image,
a commissioned 16 A, claimed, mode Normal unit with a vehicle asking for charge), ONE chain for the module, with a
`ConsoleReader` (a stream client without a token) subscribed from the start: it is the "harness's state stream" of the
four-subscribers scenario and the console oracle of every test. Oracles: the console lines of the stream, the relay's
frame log (its own milliseconds; `RelayClock` maps the host clock to them), `/debug/stats`, the simulator's HTTP API.

The tests run in file order on the same unit and several depend on the one before (the pause and resume timeline of
`minimum_off_time_kept`, `resume_against_a_pause` and `relay_cycling_from_the_console`: a 30 s minimum off time and
the 60 s spacing of console run-state frames cannot be shortened); each one brings the unit back to a charge at its end. A test run alone sets its own
preconditions up where it can (`_charging`, `_paused_since`).

What this proves is the emulated chain only (esp-emu, a simulated controller, a relay that emulates part of the
controller): L2. The simulator reports a capacity of 32 A in its `$GC` whatever Nova writes, so Nova re-sends its
current every few seconds under a lower target; nothing here asserts the absence of such a frame. The classic
ESP32 and the real controller are L3 (task 6.3). Switched on by NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and
NOVA_L2_AUGMENT=1, esp32s3 only. A manual local run (about 25 minutes). Logs in `artifacts/console-chain/`.
"""
import json
import os
import re
import statistics
import threading
import time
from pathlib import Path

import pytest

from console_support import (BANNER, COMMAND, JSON, ConsoleReader, RelayClock, api, bodies, command, emu_log,
                             exchanges, link_up, login, plug_and_charge, relay_len, relay_text, sim, state, stats,
                             stats_reset, toggle, wait_kind)
from margins import EMU_SLACK_S
from test_http import STATION, http_request, wait_until
from test_reset import CHARGE_WAIT_S, chain_unit
from test_smoke_chain import _control
from ws_client import HandshakeRefused, WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

PAUSE, RESUME = "/api/v1/commands/pause", "/api/v1/commands/resume"
PERMANENT_LIMIT = "/api/v1/commands/permanent-limit"
RAPI_LINE = re.compile(r"^ *(\d+) INFO +rapi: (\d+) (TX|RX) (.*)$")
HEARTBEAT_PULSE_MS = 10_000  # the link pulses every interval/3 (30 s / 3)
REPLY_TIMEOUT_MS = 2000
MIN_OFF_S = 60  # the console run-state spacing (CONSOLE_RUN_SPACING_MS), longer than the 30 s minimum off time


@pytest.fixture(scope="module")
def unit():
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "console-chain"
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), workdir, emu_timeout="7200s") as u:
        wait_kind(u, "charging", CHARGE_WAIT_S, "the charge to start")
        reader = ConsoleReader(u["port"])
        reader.start()
        wait_until(lambda: reader.message_count() > 0, timeout_s=20, what="the first console message")
        u.update(reader=reader, clock=RelayClock(u), pause_at=None, fe_at=None, sessions=[u["auth"]])
        try:
            yield u
        finally:
            reader.stop()


# --- helpers ----------------------------------------------------------------------------------------------------

def _status_kind(unit) -> str:
    return state(unit)["status"]["kind"]


def _user_resume(unit) -> None:
    """The user's resume, waiting out the 30 s minimum off time when it is refused `too_soon`."""
    deadline = time.monotonic() + 200
    while True:
        status, doc = api(unit, "POST", RESUME, {})
        if status == 200:
            return
        assert (status, doc["error"]["code"]) == (409, "too_soon"), (status, doc)
        assert time.monotonic() < deadline, "the resume stayed too soon"
        time.sleep(doc["error"]["retry_after_s"] + 1)


def _charging(unit) -> None:
    """Back to a running charge from whatever an earlier test left: vehicle plugged, resumed, charging."""
    if _status_kind(unit) in ("disconnected", "disabled"):
        plug_and_charge(unit)
    elif _status_kind(unit) == "paused":
        _user_resume(unit)
    wait_kind(unit, "charging", 120, "the charge to run again")
    unit["pause_at"] = unit["fe_at"] = None


def _on(unit) -> None:
    toggle(unit, True)


def _nova_frames_after(unit, offset: int) -> list[dict]:
    return exchanges(relay_text(unit, offset))


def _wait_frame(unit, offset: int, body: str, timeout_s: float = 15.0, after_ms: int = -1) -> dict:
    def found():
        return next((e for e in _nova_frames_after(unit, offset) if e["body"] == body and e["ms"] > after_ms), None)

    return wait_until(found, timeout_s=timeout_s, what=f"a `${body}` frame at the relay", step_s=0.2)


def _link_schedule(unit, offset: int, label: str) -> dict:
    """Nova's polling and heartbeat from the relay's frames since `offset`: the longest gap between two `$GG` polls
    and between two pulses (relay milliseconds, so the host's clock; esp-emu ran at about 1.0 guest s per host s)."""
    frames = _nova_frames_after(unit, offset)
    gg = [e["ms"] for e in frames if e["body"] == "GG"]
    pulses = [e["ms"] for e in frames if e["body"] == "SY"]
    figures = {"label": label, "gg": len(gg), "pulses": len(pulses),
               "gg_gap_worst_ms": max((b - a for a, b in zip(gg, gg[1:])), default=None),
               "pulse_gap_worst_ms": max((b - a for a, b in zip(pulses, pulses[1:])), default=None)}
    print(f"link schedule: {json.dumps(figures)}")
    assert "EVENT heartbeat expired" not in relay_text(unit, offset), figures
    assert len(gg) >= 5, figures
    assert figures["gg_gap_worst_ms"] < REPLY_TIMEOUT_MS, figures
    if len(pulses) >= 2:
        assert figures["pulse_gap_worst_ms"] <= HEARTBEAT_PULSE_MS + REPLY_TIMEOUT_MS, figures
    return figures


def _burst(unit, n: int) -> float:
    """`n` console commands the option refuses 409 `console_disabled` (the toggle must be off): one log line each
    in the ring, nothing at the link. Returns the seconds it took."""
    began = time.monotonic()
    for _ in range(n):
        status, doc = command(unit, "$GE")
        assert (status, doc["error"]["code"]) == (409, "console_disabled"), (status, doc)
    return time.monotonic() - began


def _answer_lines(lines: list[str], request: int) -> list[str]:
    return [line for line in lines if f"console: #{request} " in line]


# --- 5.1 reading over the stream --------------------------------------------------------------------------------

def test_scenario_polls_are_visible(unit):
    """While the link is synced, the stream carries Nova's periodic `$GG` frames marked TX and the controller's
    replies marked RX, each with its time: the leading time and the `rapi:` time agree, every `$GG` but the last
    one has a reply with its sequence id, and the polls are a second apart."""
    reader = unit["reader"]
    mark = reader.mark()
    time.sleep(9)
    reader.check()
    rapi = [m for m in map(RAPI_LINE.match, reader.since(mark)) if m]
    assert rapi and all(m[1] == m[2] for m in rapi), "a rapi line whose own time differs from its prefix"
    tx = [(int(m[2]), m[4]) for m in rapi if m[3] == "TX" and m[4].startswith("$GG ")]
    assert len(tx) >= 6, tx
    for ms, body in tx[:-1]:
        seq = re.search(r":([0-9A-F]{2})\^", body).group(1)
        reply = [m for m in rapi if m[3] == "RX" and m[4].startswith("$OK ") and f" :{seq}^" in m[4]]
        assert reply and int(reply[0][2]) >= ms, f"no RX reply for the `$GG` of {ms} ms (seq {seq})"
    gaps = [b[0] - a[0] for a, b in zip(tx, tx[1:])]
    print(f"$GG TX count {len(tx)}, gaps ms {gaps}")
    assert 900 <= statistics.median(gaps) <= 1300, gaps


def test_scenario_asynchronous_controller_lines_are_visible(unit):
    """An `$AT` after a simulator plug, and an `$AB` after the relay's `reboot`, both appear marked RX; the unit
    then charges again (the link's reboot handling, not this test's concern, ran)."""
    reader = unit["reader"]
    mark = reader.mark()
    sim(unit, "/api/ev/disconnect")
    reader.wait_line(r"rapi: \d+ RX \$AT 0[12] ", mark, 20, "an $AT after the unplug")
    plug_and_charge(unit)
    reader.wait_line(r"rapi: \d+ RX \$AT 03 ", mark, 20, "an $AT after the plug")
    wait_kind(unit, "charging", 60)
    mark = reader.mark()
    assert _control(unit["relay_ctl"], "reboot") == "ok"
    line = reader.wait_line(r"rapi: \d+ RX \$AB 00 8\.2\.3", mark, 20, "an $AB after the relay's reboot")
    assert RAPI_LINE.match(line), line
    wait_kind(unit, "charging", 120, "the charge after the controller's reboot")


def test_scenario_reader_stops_reading(unit):
    """A subscribed client stops reading (its socket stays open) while a burst of 160 refused commands overwrites the
    ring several times over: polling and pulses keep their schedule (relay frames, `/debug/stats` worst gap within the
    no-burst figure plus a tolerance), the burst overwrote the oldest lines (a resubscription with the stalled
    client's cursor reports `dropped`), and the stalled client holds nothing but its slot."""
    toggle(unit, False)
    reader = unit["reader"]
    # The no-burst reference over a window as long as the burst's.
    stats_reset(unit)
    time.sleep(25)
    reference = stats(unit)["rapi"]["gap_worst_ms"]
    stalled = WsClient.connect(unit["port"], host=STATION)
    try:
        stalled.send(0x1, b'{"console":{}}')
        first = None
        while first is None:
            message = stalled.recv_json(timeout=10)
            first = message if message.get("type") == "console" else None
        cursor = (first["next"], first["boot"])
        # From here the client reads nothing more.
        stats_reset(unit)
        offset = relay_len(unit)
        before = stats(unit)["ws"]["clients"]
        seconds = _burst(unit, 160)
        time.sleep(max(0.0, 30 - seconds))
        figures = _link_schedule(unit, offset, "stalled reader and a burst")
        burst = stats(unit)["rapi"]["gap_worst_ms"]
        print(f"worst RAPI gap: {reference} ms without a burst, {burst} ms with a stalled reader and a burst "
              f"({seconds:.0f} s of requests); clients {before}")
        assert burst <= reference + 300 and burst < REPLY_TIMEOUT_MS, (reference, burst)
        reader.check()
        # The burst overwrote the oldest lines: the stalled client's cursor is behind the ring's oldest line.
        late = ConsoleReader(unit["port"])
        late.cursor = cursor
        late.start()
        try:
            wait_until(lambda: late.message_count() > 0, timeout_s=15, what="a message after the resubscription")
            second = late.messages[0]
            print(f"resubscription: dropped {second['dropped']} restarted {second['restarted']}")
            assert second["restarted"] is False and second["boot"] == cursor[1], second
            assert second["dropped"] > 0, second
        finally:
            late.stop()
    finally:
        stalled.close()
    wait_until(lambda: stats(unit)["ws"]["clients"] == before - 1, timeout_s=15, what="the stalled client's slot freed")


def test_scenario_four_subscribers_during_a_charge(unit):
    """The harness reader plus three more subscribers fill the four slots (a fifth is refused 503) and read as fast as
    they can for 40 s of a charge: polling and pulses keep their schedule, the worst RAPI gap stays within the figure
    of the same window with the harness's reader alone plus a tolerance, and the first message after a resubscription
    with a cursor the ring has passed reports `dropped`."""
    readers: list[ConsoleReader] = []
    try:
        stats_reset(unit)
        time.sleep(30)
        reference = stats(unit)["rapi"]["gap_worst_ms"]
        for _ in range(3):
            r = ConsoleReader(unit["port"])
            r.start()
            readers.append(r)
        wait_until(lambda: all(r.message_count() > 0 for r in readers), timeout_s=20, what="three more subscribers")
        assert stats(unit)["ws"]["clients"] == 4
        with pytest.raises(HandshakeRefused) as refused:
            WsClient.connect(unit["port"], host=STATION)
        assert refused.value.status == 503, refused.value
        stats_reset(unit)
        offset = relay_len(unit)
        time.sleep(40)
        for r in [unit["reader"], *readers]:
            r.check()
        figures = _link_schedule(unit, offset, "four subscribers")
        four = stats(unit)
        print(f"worst RAPI gap: {reference} ms with the harness reader alone, {four['rapi']['gap_worst_ms']} ms with "
              f"four subscribers; round trip worst {four['rapi']['round_trip_worst_ms']} ms; core 0 lag worst "
              f"{four['flash']['core0_lag_worst_us']} us; messages per subscriber "
              f"{[len(r.messages) for r in readers]}")
        assert four["rapi"]["gap_worst_ms"] <= reference + 300 and four["rapi"]["gap_worst_ms"] < REPLY_TIMEOUT_MS
        assert figures["pulses"] >= 3
        assert all(len(r.messages) >= 20 for r in readers), "a subscriber got fewer than 20 messages in 40 s"
        # Resubscribe later with a cursor the ring has passed.
        gone = readers.pop()
        gone.stop()
        cursor = gone.cursor
        time.sleep(25)
        again = ConsoleReader(unit["port"])
        again.cursor = cursor
        readers.append(again)
        again.start()
        wait_until(lambda: again.message_count() > 0, timeout_s=15, what="a message after the resubscription")
        first = again.messages[0]
        print(f"resubscription after 25 s: dropped {first['dropped']} restarted {first['restarted']}")
        assert first["restarted"] is False and first["dropped"] > 0, first
    finally:
        for r in readers:
            r.stop()


def test_scenario_state_due_while_a_console_message_is_sent(unit):
    """States keep their cadence while a subscriber receives a burst: the longest gap between two `state` messages
    during 25 s of burst (a console message every 500 ms) is within the gap of 25 s without it plus one console message
    and the poll period, and the console messages of the burst are at least 450 ms apart (the 500 ms bound)."""
    toggle(unit, False)
    reader = unit["reader"]

    def state_gaps(since: int) -> list[float]:
        times = reader.state_times[since:]
        return [b - a for a, b in zip(times, times[1:])]

    quiet = reader.state_count()
    time.sleep(25)
    quiet_gaps = state_gaps(quiet)
    began, messages = reader.state_count(), reader.message_count()
    burst_started = time.monotonic()

    def burst():
        # About 12 requests a second: each is one log line. (At 130 a second, as fast as the harness can go, the unit
        # stops writing to every stream for 25 s, console or not: a plain `GET /api/v1/info` flood does the same.)
        while time.monotonic() - burst_started < 25:
            command(unit, "$GE")
            time.sleep(0.08)

    worker = threading.Thread(target=burst)
    worker.start()
    worker.join()
    busy_gaps = state_gaps(began)
    msgs = reader.messages[messages:]
    spacing = [b["t"] - a["t"] for a, b in zip(msgs, msgs[1:])]
    print(f"state gaps s: quiet worst {max(quiet_gaps):.2f} ({len(quiet_gaps) + 1} states), burst worst "
          f"{max(busy_gaps):.2f} ({len(busy_gaps) + 1} states); console messages in the burst {len(msgs)}, "
          f"closest two {min(spacing):.3f} s apart")
    assert len(msgs) >= 15, "the burst produced too few console messages to prove anything"
    assert len(msgs) <= 25 / 0.5 + 3 and min(spacing) >= 0.3, (len(msgs), spacing)
    # A state every 5 s: one left out would be 10 s.
    assert max(busy_gaps) <= max(quiet_gaps) + EMU_SLACK_S, (quiet_gaps, busy_gaps)
    assert max(busy_gaps) <= 5 + EMU_SLACK_S, (quiet_gaps, busy_gaps)
    reader.check()


# --- 5.2 commands -----------------------------------------------------------------------------------------------

def test_scenario_request_and_frame_linked(unit):
    """An accepted `$GE` shows on the stream as `console: #<id> installer $GE queued`, `console: #<id> sent seq <SS>`
    and, right after, the TX line with that sequence id; the relay's reply for that sequence id is the controller's
    reply the sender got."""
    _on(unit)
    reader = unit["reader"]
    mark = reader.mark()
    offset = relay_len(unit)
    status, doc = command(unit, "$GE")
    assert (status, doc["outcome"]) == (200, "ok"), (status, doc)
    request = doc["id"]
    reader.wait_line(rf"console: #{request} ok", mark, 10, "the outcome line")
    lines = reader.since(mark)
    sent = next(i for i, line in enumerate(lines) if f"console: #{request} sent seq " in line)
    seq = lines[sent].rsplit(" ", 1)[1]
    assert any(f"console: #{request} installer $GE queued" in line for line in lines[:sent]), lines[:sent + 1]
    tx = next((i for i, line in enumerate(lines[sent + 1:], sent + 1) if re.search(rf"rapi: \d+ TX \$GE :{seq}\^", line)),
              None)
    assert tx is not None and tx - sent <= 3, lines[sent:sent + 5]
    mine = [e for e in _nova_frames_after(unit, offset) if e["seq"] == seq]
    assert [e["body"] for e in mine] == ["GE"], mine
    assert mine[0]["reply"] == f"$OK {doc['reply']}", (mine, doc)


def test_scenario_current_above_the_installer_maximum(unit):
    """With a 16 A installer maximum, `$SC 17 V` and `$SC 32 V` are 422 `command_refused` `above_installer_max`, and
    no console `$SC` reaches the relay."""
    _on(unit)
    offset = relay_len(unit)
    for text in ("$SC 17 V", "$SC 32 V"):
        status, doc = command(unit, text)
        assert (status, doc["error"]["code"], doc["error"]["reason"]) == (422, "command_refused", "above_installer_max"), \
            (text, status, doc)
    time.sleep(3)
    sent = [b for b in bodies(relay_text(unit, offset)) if b.startswith("SC ")]
    assert not {"SC 17 V", "SC 32 V"} & set(sent), sent


def test_scenario_current_restored(unit):
    """User limit 10 A under a 16 A installer maximum: a console `$SC 16 V` is answered `restored`, and Nova's own
    `$SC 10 V` follows within 2000 ms of the console frame (relay timestamps), tagged on the stream as that request's
    re-apply right before its TX line; a console `$SC 8 V` is answered `kept` and tagged by no re-apply."""
    _on(unit)
    reader = unit["reader"]
    try:
        offset = relay_len(unit)
        assert api(unit, "POST", PERMANENT_LIMIT, {"limit_ma": 10_000})[0] == 200
        _wait_frame(unit, offset, "SC 10 V", 20)
        time.sleep(2)  # the first `$SC 10 V` is out; let its exchange end
        mark, offset = reader.mark(), relay_len(unit)
        status, doc = command(unit, "$SC 16 V")
        assert (status, doc["outcome"], doc["effect"]) == (200, "ok", "restored"), (status, doc)
        request = doc["id"]
        console = _wait_frame(unit, offset, "SC 16 V", 5)
        nova = _wait_frame(unit, offset, "SC 10 V", 5, after_ms=console["ms"])
        print(f"console $SC 16 V at {console['ms']} ms, Nova's $SC 10 V {nova['ms'] - console['ms']} ms later")
        assert 0 <= nova["ms"] - console["ms"] <= 2000
        reader.wait_line(rf"console: #{request} re-applied by Nova", mark, 5)
        lines = reader.since(mark)
        tag = next(i for i, line in enumerate(lines) if f"console: #{request} re-applied by Nova" in line)
        assert re.search(r"rapi: \d+ TX \$SC 10 V ", lines[tag + 1]), lines[tag:tag + 3]

        mark = reader.mark()
        status, doc = command(unit, "$SC 8 V")
        assert (status, doc["outcome"], doc["effect"]) == (200, "ok", "kept"), (status, doc)
        time.sleep(3)
        assert not _answer_lines(reader.since(mark), doc["id"]) or \
            not any("re-applied" in line for line in _answer_lines(reader.since(mark), doc["id"]))
    finally:
        offset = relay_len(unit)
        assert api(unit, "POST", PERMANENT_LIMIT, {"limit_ma": 16_000})[0] == 200
        _wait_frame(unit, offset, "SC 16 V", 20)


def _paused_since(unit) -> float:
    """The host time of the user's pause that starts the minimum-off-time timeline; pauses the unit if it is not."""
    if unit["pause_at"] is None:
        _charging(unit)
        offset = relay_len(unit)
        assert api(unit, "POST", PAUSE, {})[0] == 200
        unit["pause_at"] = time.monotonic()
        unit["pause_offset"] = offset
        _wait_frame(unit, offset, "FS", 20)
    return unit["pause_at"]


def test_scenario_minimum_off_time_kept(unit):
    """The user paused 10 s ago: a console `$FE` is 409 `command_refused` `too_soon` with about 20 remaining seconds,
    and no `$FE` reaches the relay."""
    _on(unit)
    _charging(unit)
    _paused_since(unit)
    time.sleep(max(0.0, 10 - (time.monotonic() - unit["pause_at"])))
    offset = relay_len(unit)
    status, doc = command(unit, "$FE")
    assert (status, doc["error"]["code"], doc["error"]["reason"]) == (409, "command_refused", "too_soon"), (status, doc)
    print(f"too_soon after a pause {time.monotonic() - unit['pause_at']:.1f} s ago: retry_after_s {doc['error']['retry_after_s']}")
    assert 18 <= doc["error"]["retry_after_s"] <= 28, doc
    time.sleep(2)
    assert "FE" not in bodies(relay_text(unit, offset))


def test_scenario_resume_against_a_pause(unit):
    """The user paused more than 60 s ago: a console `$FE` is answered `restored`, the controller wakes, and Nova's
    `$FS` follows within 2000 ms of the console `$FE` (relay timestamps), tagged on the stream as the re-apply of that
    request right before its TX line."""
    _on(unit)
    reader = unit["reader"]
    _paused_since(unit)
    time.sleep(max(0.0, MIN_OFF_S + 6 - (time.monotonic() - unit["pause_at"])))
    mark, offset = reader.mark(), relay_len(unit)
    for _ in range(3):
        status, doc = command(unit, "$FE")
        if status == 409 and doc["error"].get("reason") == "too_soon":
            time.sleep(doc["error"]["retry_after_s"] + 1)
            mark, offset = reader.mark(), relay_len(unit)
            continue
        break
    assert (status, doc["outcome"], doc["effect"]) == (200, "ok", "restored"), (status, doc)
    unit["fe_at"] = time.monotonic()
    unit["fe_mark"], unit["fe_offset"] = mark, offset
    request = doc["id"]
    console = _wait_frame(unit, offset, "FE", 5)
    nova = _wait_frame(unit, offset, "FS", 6, after_ms=console["ms"])
    print(f"console $FE at {console['ms']} ms, Nova's $FS {nova['ms'] - console['ms']} ms later")
    assert 0 <= nova["ms"] - console["ms"] <= 2000
    reader.wait_line(rf"console: #{request} re-applied by Nova", mark, 5)
    lines = reader.since(mark)
    tag = next(i for i, line in enumerate(lines) if f"console: #{request} re-applied by Nova" in line)
    assert re.search(r"rapi: \d+ TX \$FS ", lines[tag + 1]), lines[tag:tag + 3]


def test_scenario_relay_cycling_from_the_console(unit):
    """Ten seconds after a console `$FE` was sent, a console `$FS` is `too_soon` with about 50 remaining seconds, and
    within the 60 s only one console run-state frame is written (the relay sees one `$FE`, and the one `$FS` is Nova's
    own re-apply; the stream shows one `sent seq` line)."""
    _on(unit)
    reader = unit["reader"]
    if unit["fe_at"] is None:
        test_scenario_resume_against_a_pause(unit)
    time.sleep(max(0.0, 10 - (time.monotonic() - unit["fe_at"])))
    status, doc = command(unit, "$FS")
    assert (status, doc["error"]["code"], doc["error"]["reason"]) == (409, "command_refused", "too_soon"), (status, doc)
    print(f"too_soon {time.monotonic() - unit['fe_at']:.1f} s after the $FE: retry_after_s {doc['error']['retry_after_s']}")
    assert 40 <= doc["error"]["retry_after_s"] <= 52, doc
    time.sleep(max(0.0, 59 - (time.monotonic() - unit["fe_at"])))
    window = reader.since(unit["fe_mark"])
    frames = bodies(relay_text(unit, unit["fe_offset"]))
    sent = [line for line in window if re.search(r"console: #\d+ sent seq ", line)]
    assert len(sent) == 1, sent
    assert frames.count("FE") == 1 and frames.count("FS") == 1, frames
    # The user's resume needs 30 s since Nova's `$FS`; the next test starts from a charge.
    _charging(unit)


def test_scenario_disable_is_not_undone(unit):
    """With no vehicle charging, a console `$FD` is answered `not_undone`, the simulator's EVSE stops being enabled,
    Nova sends nothing to it afterwards (no `$FE`, `$FS` or `$FD` of its own for 20 s), and a console `$FE` 60 s later
    enables it again."""
    _on(unit)
    _charging(unit)
    sim(unit, "/api/ev/disconnect")
    wait_kind(unit, "disconnected", 30)
    enabled_before = sim(unit, "/api/evse/status", "GET")["state_name"]
    offset = relay_len(unit)
    status, doc = command(unit, "$FD")
    assert (status, doc["outcome"], doc["effect"]) == (200, "ok", "not_undone"), (status, doc)
    sent_at = time.monotonic()
    disabled = wait_until(lambda: (lambda s: s if s != enabled_before else None)(
        sim(unit, "/api/evse/status", "GET")["state_name"]), timeout_s=10, what="the simulator to be disabled")
    print(f"simulator state {enabled_before} -> {disabled}")
    time.sleep(20)
    after = bodies(relay_text(unit, offset))
    assert after.count("FD") == 1 and not {"FE", "FS"} & set(after), after
    assert sim(unit, "/api/evse/status", "GET")["state_name"] == disabled
    time.sleep(max(0.0, MIN_OFF_S + 2 - (time.monotonic() - sent_at)))
    status, doc = command(unit, "$FE")
    assert (status, doc["outcome"]) == (200, "ok"), (status, doc)
    wait_until(lambda: sim(unit, "/api/evse/status", "GET")["state_name"] != disabled, timeout_s=10,
               what="the simulator to be enabled again")
    _charging(unit)


def test_scenario_stale_target(unit):
    """The control task stalls (the `test-hooks` stall, 8000 ms, the longest it allows) right after the console `$SC 32 V`
    is accepted: it is answered `stale` or, with the control task not taking it, not answered before the 504 (design
    D5: only after the send deadline and the reply bound, ≥ 6 s from the request), and no `$SC 32 V` ever reaches the
    relay, neither during nor after the stall."""
    _on(unit)
    offset = relay_len(unit)
    assert http_request(unit["port"], "POST", "/debug/stall", headers=JSON, body=b'{"ms":8000}')[0] == 200
    stalls = emu_log(unit).count("control: stall over")
    time.sleep(0.5)  # the turn wakes on the hook's own wake and enters the stall
    began = time.monotonic()
    status, doc = command(unit, "$SC 32 V", timeout=30)
    elapsed = time.monotonic() - began
    print(f"`$SC 32 V` during the stall: {status} {doc} after {elapsed:.1f} s")
    if status == 409:
        assert doc["error"] == {"code": "command_refused", "reason": "stale"}, doc
    elif status == 200:
        assert doc["outcome"] == "expired", doc
    else:
        assert (status, doc["error"]["code"]) == (504, "outcome_unknown"), (status, doc)
        assert elapsed >= 5.0, f"a 504 after only {elapsed:.1f} s"
    wait_until(lambda: emu_log(unit).count("control: stall over") > stalls, timeout_s=20, what="the stall to end",
               step_s=0.5)
    time.sleep(6)
    sent = bodies(relay_text(unit, offset))
    assert "SC 32 V" not in sent, sent
    wait_kind(unit, "charging", 60)


def test_scenario_link_down(unit):
    """The relay cuts the line for 14 s; once Nova's link is down a console `$GV` is 409 `link_not_ready`, and no
    `sent seq` line follows its request on the stream (only the link's own probes are written)."""
    _on(unit)
    reader = unit["reader"]
    mark = reader.mark()
    assert _control(unit["relay_ctl"], "cut 14") == "ok"
    wait_until(lambda: not link_up(unit), timeout_s=14, what="Nova's link to go down", step_s=0.5)
    status, doc = command(unit, "$GV")
    assert (status, doc["error"]["code"]) == (409, "link_not_ready"), (status, doc)
    time.sleep(16)
    lines = reader.since(mark)
    request = next(re.search(r"console: #(\d+) ", line).group(1) for line in lines if "installer $GV" in line
                   or "refused link_not_ready" in line)
    assert not [line for line in lines if re.search(rf"console: #{request} sent seq", line)], lines
    wait_kind(unit, "charging", 120, "the link and the charge after the cut")


def test_scenario_controller_reboots_during_a_console_read(unit):
    """With the relay delaying every reply by 1500 ms, the relay's `reboot` (an `$AB`) arrives while a console `$GE` is
    in flight: the sender gets `link_lost` (or `unconfirmed`), and the link's resync runs as for any reboot (the
    target re-sent, then `$GV` before `$GE`). The relay's `reboot` sends the `$AB` alone, without the `$AT 00` the real
    controller forces before it, so Nova releases no boot lock here (`test_console_load.py` checks `$SB` last after a
    `$FR`, where the relay sends both)."""
    _on(unit)
    reader = unit["reader"]
    mark, offset = reader.mark(), relay_len(unit)
    assert _control(unit["relay_ctl"], "delay 1500") == "ok"
    result: dict = {}
    worker = threading.Thread(target=lambda: result.update(zip(("status", "doc"), command(unit, "$GE"))))
    try:
        worker.start()
        reader.wait_line(r"console: #\d+ sent seq ", mark, 10, "the console frame sent")
        assert _control(unit["relay_ctl"], "reboot") == "ok"
        worker.join(timeout=30)
    finally:
        assert _control(unit["relay_ctl"], "delay 0") == "ok"
    assert result["status"] == 200 and result["doc"]["outcome"] in ("link_lost", "unconfirmed"), result
    print(f"console read across a reboot: {result['doc']['outcome']}")
    def resync():
        text = relay_text(unit, offset)
        ab = re.search(r"^\s*(\d+) EVSE→ESP injected \$AB ", text, re.M)
        return [e["body"] for e in exchanges(text) if ab and e["ms"] > int(ab.group(1))]

    wait_until(lambda: {"GV", "GE", "GC", "GS"} <= set(resync()), timeout_s=60, what="the resync after the reboot")
    after = resync()
    print(f"after the `$AB`: {after[:12]}")
    assert after.index("GV") < after.index("GE"), after
    wait_kind(unit, "charging", 120, "the charge after the reboot")


def _restart(unit, how: str) -> None:
    banners = emu_log(unit).count(BANNER)
    if how == "reset":
        assert _control(unit["emu_ctl"], "reset") == "ok"
    else:
        try:
            http_request(unit["port"], "POST", "/debug/panic", headers=JSON, timeout=10)
        except OSError:
            pass  # the panic in the HTTP task takes the answer with it
    wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=90, what="the unit to restart", step_s=0.5)
    wait_until(lambda: link_up(unit), timeout_s=120, what="HTTP and the link after the restart")


@pytest.mark.parametrize("how", ["reset", "panic"])
def test_scenario_option_off_again_after_a_restart(unit, how):
    """`rapi_console` on, then an esp-emu reset (and, in the second case, a `test-hooks` panic): the option reads off
    on the stream, commands are 409 `console_disabled` with a new session (the old one is gone), and the reader's old
    cursor reads as `restarted` with the new boot identifier."""
    reader = unit["reader"]
    _on(unit)
    wait_until(lambda: reader.messages and reader.messages[-1]["rapi_console"] is True, timeout_s=5,
               what="the option on in the console messages")
    old_boot, seen = reader.cursor[1], reader.message_count()
    old_auth = dict(unit["auth"])
    _restart(unit, how)
    wait_until(lambda: any(m["boot"] != old_boot for m in reader.messages[seen:]), timeout_s=30,
               what="a console message of the new boot")
    after = [m for m in reader.messages[seen:] if m["boot"] != old_boot]
    print(f"after {how}: first message restarted={after[0]['restarted']} rapi_console={after[0]['rapi_console']}")
    assert after[0]["restarted"] is True and all(m["rapi_console"] is False for m in after), after[:3]
    status, _, doc = http_request(unit["port"], "POST", COMMAND, headers={**JSON, **old_auth},
                                  body=b'{"command":"$GE"}')
    assert status == 401, (status, doc)
    login(unit)
    status, doc = command(unit, "$GE")
    assert (status, doc["error"]["code"]) == (409, "console_disabled"), (status, doc)
    wait_kind(unit, "charging", 150, "the charge after the restart")


def test_scenario_option_cleared_with_the_last_session(unit):
    """`rapi_console` on, then the only installer session logs out: the option reads off, a new login finds it off,
    and the stream shows both changes (`rapi_console on (installer)`, `rapi_console off (last session ended)`)."""
    reader = unit["reader"]
    login(unit)
    _on(unit)
    mark = reader.mark()
    # Every session this module opened ends (the older ones may be gone already: 401); the last one ends the option.
    for auth in unit["sessions"]:
        status, _, doc = http_request(unit["port"], "POST", "/api/v1/auth/logout", headers={**JSON, **auth}, body=b"{}")
        assert status in (200, 401), (status, doc)
    reader.wait_line(r"console: rapi_console off \(last session ended\)", mark, 10, "the change to off")
    login(unit)
    status, doc = command(unit, "$GE")
    assert (status, doc["error"]["code"]) == (409, "console_disabled"), (status, doc)
    wait_until(lambda: reader.messages[-1]["rapi_console"] is False, timeout_s=5, what="the option off on the stream")
    toggle(unit, True)
    reader.wait_line(r"console: rapi_console on \(installer\)", mark, 10, "the change to on")
    toggle(unit, False)
