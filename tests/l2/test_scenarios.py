"""L2: the mandatory scenarios of addendum section 4 that had no test yet (change m1-firmware-integration, task 8.1,
design D15 table): 2 (plug, charge, unplug), 3 (user limit down then up), 4 (controller reboot, the "no false stop"
half), 5 (Nova reboot through `--control-tcp`, records surviving), 6 (RAPI link cut 10 s and 90 s) and 7 (dropped,
corrupted and garbage frames). Scenario 1 is `test_smoke_chain.py::test_scenario_cold_boot_resync_order` and
`test_scenario_boot_lock_released_only_after_a_current_generation_target`; scenario 4's resync order is
`test_scenario_controller_reboot_target_resent_before_gv` (the table of design D15 lists the mapping).

Chain of `test_reset.chain_unit`: the simulator (OpenEVSE_Emulator, its REST API plugs and unplugs the vehicle)
behind nova-rapi-relay `--strict --augment`, esp-emu running the `test` image with `hostfwd` to its port 80, and an
`nvs` image of a commissioned (16000 mA), claimed, mode Normal unit. Scenarios 2, 3, 4, 7 and 6 share one unit, in file
order (each leaves it charging at 16 A again); scenario 5 resets the chip and has a unit of its own. The oracles are
Nova's console (guest clock, the order of its lines), the relay's frame log and `/debug/stats`, the simulator's
REST status (the current it applies) and the WebSocket stream.

What this proves is the emulated chain only: the relay's heartbeat is a model of the controller (README), the
simulator is not the controller, and esp-emu keeps its own clock (the 10 s and 90 s of a cut are host seconds; the
link's own timing is read from the guest console). Not covered: a real controller, the classic ESP32 (esp-emu never
returns from `WifiController::new` there, so every test here skips on the emu image) and hardware timing. Needs
NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1 (ci-run.sh sets all three for `nova` images), esp32s3 only.
Logs in `artifacts/scenarios/`.

Simulator divergence the relay's `--augment` corrects, so these scenarios mean what they say: `$GC` (the fourth
field follows the last `$SC`, so every decrease would lower Nova's "controller maximum" for good). The session
energy is Nova's own (`energy.*`, m2-phases-energy-meter); `$GU` is asked only by the installer's meter import.
"""
import json
import os
import re
import time
from pathlib import Path

import pytest

from test_http import STATION, http_request, wait_until
from test_reset import BANNER, CHARGE_WAIT_S, _log, _login, _sim, _state, chain_unit
from test_smoke_chain import _control
from ws_client import WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

JSON = {"Content-Type": "application/json"}
PERMANENT_LIMIT = "/api/v1/commands/permanent-limit"
INSTALLER_MAX_MA = 16_000
# One control cycle: the longest a control turn waits with nothing to do (`control::PUBLISH_PERIOD_MS`, design D4).
CONTROL_CYCLE_MS = 500
SAME_TURN_MS = 20  # a frame and an event line of one control turn: console stamps up to this far apart
REPLY_TIMEOUT_MS = 2000  # rapi::link reply timeout
STATE_READ_RETRY_MS = 1000  # rapi::link spacing after a failed `$GS`; other due polls may go first

_TX = re.compile(r"^\s*(\d+) INFO +rapi: \d+ TX \$(\S+(?: \S+)*?)(?: :[0-9A-F]{2})?\^[0-9A-F]{2}", re.M)
_RX_OK = re.compile(r"^\s*(\d+) INFO +rapi: \d+ RX \$OK ", re.M)
_EVENT = re.compile(r"^\s*(\d+) INFO +\S+: charger: event \d+ (.*)$", re.M)
_SETTINGS = re.compile(r"Settings\(UserSettings \{ mode: \w+, permanent_ma: (\d+),")
_RELAY_LINE = re.compile(r"^\s*(\d+) (ESP→EVSE|EVSE→ESP) (forwarded|answered|injected|dropped) (.*)$", re.M)
_SEQ = re.compile(r" :[0-9A-F]{2}(?=\^|\\r|$)")


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


def _artifacts(name: str) -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "scenarios" / name


def _image() -> Path:
    return Path(os.environ.get("NOVA_L2_IMAGE", ""))


@pytest.fixture(scope="module")
def charging():
    """One commissioned unit with a vehicle charging at 16 A, shared by scenarios 2, 3, 4, 7 and 6."""
    if os.environ.get("NOVA_L2_AUGMENT") != "1":
        _missing("the heartbeat model and the `$GU`/`$GC` corrections need the relay's --augment (NOVA_L2_AUGMENT=1)")
    with chain_unit(_image(), _artifacts("shared"), emu_timeout="2400s") as unit:
        _wait_state(unit, lambda s: s["status"]["kind"] == "charging" and s["link"] == "up", "the charge to start",
                    CHARGE_WAIT_S)
        yield unit


# ---- helpers ----------------------------------------------------------------------------------------------------

def _wait_state(unit, check, what: str, timeout_s: float, step_s: float = 0.5) -> dict:
    return wait_until(lambda: (lambda s: s if check(s) else None)(_state(unit["port"])), timeout_s=timeout_s,
                      what=what, step_s=step_s)


def _post(unit, path: str, body: dict) -> tuple[int, dict | None]:
    status, _, doc = http_request(unit["port"], "POST", path, headers=JSON, body=json.dumps(body).encode(), timeout=20)
    return status, doc


def _uptime_ms(unit) -> int:
    status, _, doc = http_request(unit["port"], "GET", "/debug/stats", timeout=10)
    assert status == 200, (status, doc)
    return doc["uptime_ms"]


def _sim_amps(unit) -> float:
    return json.loads(_sim(unit["sim_http"], "GET", "/api/evse/status"))["actual_current"]


def _wait_sim_capacity(unit, amps: int, timeout_s: float = 20) -> None:
    """The current the simulator was told to offer (`$SC`), which no vehicle limit caps (the simulated vehicle's own
    7.2 kW limit keeps its actual current under 32 A)."""
    wait_until(lambda: json.loads(_sim(unit["sim_http"], "GET", "/api/evse/status"))["current_capacity"] == amps,
               timeout_s=timeout_s, what=f"the simulator offering {amps} A", step_s=0.5)


def _wait_sim_amps(unit, amps: float, timeout_s: float = 20) -> None:
    wait_until(lambda: _sim_amps(unit) == amps, timeout_s=timeout_s, what=f"the simulator at {amps} A", step_s=0.5)


def _console_from(unit, start: int) -> str:
    return _log(unit)[start:]


def _tx_frames(console: str) -> list[tuple[int, str]]:
    """(guest ms, body) of every command Nova wrote, from its console, in order."""
    return [(int(m.group(1)), m.group(2)) for m in _TX.finditer(console)]


def _event_lines(console: str) -> list[tuple[int, str]]:
    return [(int(m.group(1)), m.group(2)) for m in _EVENT.finditer(console)]


def _relay_text(unit, start: int = 0) -> str:
    return unit["relay_log"].read_text(errors="replace")[start:]


def _relay_state(unit) -> dict[str, str]:
    reply = _control(unit["relay_ctl"], "state")
    assert reply.startswith("ok "), reply
    return dict(kv.split("=", 1) for kv in reply[3:].split())


def _xor_ok(escaped_frame: str) -> bool:
    """The RAPI checksum of one logged frame (`$...^XX\\r` as the relay escapes it): XOR of every byte before `^`."""
    body, _, tail = escaped_frame.partition("^")
    if not body.startswith("$") or len(tail) < 2:
        return False
    sum_ = 0
    for ch in body.encode("latin-1"):
        sum_ ^= ch
    return tail[:2] == f"{sum_:02X}"


def _marks(unit) -> tuple[int, int]:
    return len(_log(unit)), len(_relay_text(unit))


# ---- scenario 2: plug, charge, unplug ---------------------------------------------------------------------------

def _ws(unit) -> WsClient:
    deadline = time.monotonic() + 15
    while True:
        try:
            return WsClient.connect(unit["port"], host=STATION)
        except (ConnectionError, OSError):
            assert time.monotonic() < deadline, "no WebSocket connection"
            time.sleep(0.5)


def _read_until(client: WsClient, done, timeout_s: float) -> list[dict]:
    """Messages from the stream until `done(msg)`; fails after `timeout_s`."""
    seen, deadline = [], time.monotonic() + timeout_s
    while True:
        left = deadline - time.monotonic()
        assert left > 0, f"the stream never showed it; messages: {seen[-6:]}"
        msg = client.recv_json(timeout=left)
        seen.append(msg)
        if done(msg):
            return seen


def _status_events(messages: list[dict]) -> list[str]:
    return [m["event"]["status"]["kind"] for m in messages if m["type"] == "event" and m["event"]["kind"] == "status"]


def test_scenario_plug_charge_unplug(charging):
    """Scenario 2: unplug the vehicle in the simulator mid-charge, plug it in again and let it ask for charge. The
    event stream carries the status changes in order (disconnected, connected, charging; `seq` rising), the state
    follows each, the simulator applies no current while nothing is plugged and 16 A again once charging, and the
    session energy of each session (`energy.session_wh`, counted by Nova from the current reading) is monotonic and
    rises while the charge runs, stays visible after the unplug and starts again from 0 at the plug-in."""
    client = _ws(charging)
    try:
        first = client.recv_json()
        assert first["type"] == "state" and first["state"]["status"]["kind"] == "charging", first
        # A charging session: Nova counts the energy itself, 16 A x 230 V = 3680 W, about 1.02 Wh a second.
        # Read from the state resource: the stream sends a state only when something changed.
        # The session opens once the readings of the boot lock are over (its readings carry no presence, design A12):
        # the simulator charges before that, so wait for it.
        wait_until(lambda: _state(charging["port"])["energy"]["session_open"], timeout_s=90,
                   what="the session open", step_s=1.0)
        samples = []
        for _ in range(14):
            energy = _state(charging["port"])["energy"]
            assert energy["session_open"] is True, energy
            samples.append(energy["session_wh"])
            time.sleep(2.5)
        assert samples == sorted(samples), f"session energy went down during one session: {samples}"
        assert samples[-1] > samples[0], f"session energy never rose during a charge: {samples}"
        before_unplug = samples[-1]
        print(f"session 1 energy: {samples[0]} -> {before_unplug} Wh over {len(samples)} reads")

        _sim(charging["sim_http"], "POST", "/api/ev/disconnect")
        gone = _read_until(client, lambda m: m["type"] == "state" and m["state"]["status"]["kind"] == "disconnected", 30)
        _wait_sim_amps(charging, 0.0)
        # Two status readings without a vehicle close the session; its figures stay visible until the next plug-in.
        closed = wait_until(lambda: (e := _state(charging["port"])["energy"]) and not e["session_open"] and e,
                            timeout_s=30, what="the session closed after the unplug", step_s=0.5)
        assert closed["session_wh"] >= before_unplug and closed["total_wh"] >= closed["session_wh"], closed
        _sim(charging["sim_http"], "POST", "/api/ev/connect")
        plugged = _read_until(client, lambda m: m["type"] == "state" and m["state"]["status"]["kind"] == "connected", 30)
        _sim(charging["sim_http"], "POST", "/api/ev/request_charge")
        resumed = _read_until(client, lambda m: m["type"] == "state" and m["state"]["status"]["kind"] == "charging", 30)
        stream = gone + plugged + resumed
    finally:
        client.close()

    assert _status_events(stream) == ["disconnected", "connected", "charging"], _status_events(stream)
    seqs = [m["seq"] for m in stream if m["type"] == "event"]
    assert seqs == sorted(set(seqs)) and seqs, f"event seq not strictly rising: {seqs}"
    final = resumed[-1]["state"]
    assert final["link"] == "up" and final["requested"] == {"kind": "run", "current_ma": 16000}, final
    _wait_sim_amps(charging, 16.0)
    # The new session starts again at 0 Wh and is monotonic: a plug-in opens a session (m2-phases-energy-meter,
    # "A session opens at plug-in"), so it is below the first session's energy, which the unplug kept visible
    # ("A session closes at unplug and stays visible").
    later = []
    for _ in range(12):
        energy = _state(charging["port"])["energy"]
        if energy["session_open"]:
            later.append(energy["session_wh"])
        time.sleep(2.5)
    assert len(later) >= 6, f"too few session energy readings after the replug: {later}"
    assert later == sorted(later), f"session energy went down in the second session: {later}"
    assert later[0] < before_unplug, f"the second session did not start again from 0: {later} after {before_unplug}"
    assert later[-1] > later[0], f"session energy never rose in the second session: {later}"
    print(f"session 2 energy: {later}")


# ---- scenario 3: user limit down, then up -----------------------------------------------------------------------

def _set_limit(unit, limit_ma: int) -> tuple[int, int, dict | None]:
    """(status, guest uptime just before the request, body) of a permanent-limit command."""
    before = _uptime_ms(unit)
    status, doc = _post(unit, PERMANENT_LIMIT, {"limit_ma": limit_ma})
    return status, before, doc


def _first_sc_after(unit, mark: int, amps: int | None = None) -> tuple[int, str]:
    """The first `$SC n V` Nova writes after console offset `mark`, once it is on the console."""
    def sent():
        for ms, body in _tx_frames(_console_from(unit, mark)):
            if body.startswith("SC "):
                return ms, body
        return None
    found = wait_until(sent, timeout_s=15, what="a `$SC` frame", step_s=0.2)
    if amps is not None:
        assert found[1] == f"SC {amps} V", f"the first current frame is `${found[1]}`, not `$SC {amps} V`"
    return found


def test_scenario_user_limit_down_then_up(charging):
    """Scenario 3: a decrease to 10000 mA is on the wire as `$SC 10 V` within one control cycle of the moment the
    charger applied it (both read from the guest console; the first current frame after the request is that one) and
    the simulator applies 10 A; the increase back to 16000 mA, the installer maximum, is re-resolved through the caps
    and goes out as `$SC 16 V`; a request above the maximum is 422 with the bound and no frame follows. No `$SC`
    above the installer maximum is ever written. Temporary limits need the wall clock (409 `clock_not_set` on this
    unit, no SNTP): the resolver's own caps are L1 (`evse-core`)."""
    mark = len(_log(charging))
    for limit_ma, amps in ((10_000, 10), (16_000, 16)):
        start = len(_log(charging))
        status, requested_at, doc = _set_limit(charging, limit_ma)
        assert status == 200, (status, doc)
        sc_ms, _ = _first_sc_after(charging, start, amps)
        applied = wait_until(
            lambda: next((ms for ms, text in _event_lines(_console_from(charging, start))
                          if (m := _SETTINGS.search(text)) and int(m.group(1)) == limit_ma), None),
            timeout_s=15, what=f"the charger's Settings event for {limit_ma} mA", step_s=0.2)
        print(f"{limit_ma} mA: requested at >= {requested_at} ms, applied at {applied} ms, `$SC {amps} V` at {sc_ms} ms")
        assert applied >= requested_at, "the settings event came before the request"
        # The event line is logged at step 6 of the control turn (`control.rs` `events`), after the doorbell step
        # transmitted the frame in the same turn, so `$SC` may carry an earlier console stamp by the turn's own run time
        # (nightly 2026-12-13: -1 ms).
        assert -SAME_TURN_MS <= sc_ms - applied <= CONTROL_CYCLE_MS, \
            f"`$SC` {sc_ms - applied} ms after the charger applied it"
        state = _wait_state(charging, lambda s: s["limits"]["permitted_ma"] == limit_ma, f"permitted {limit_ma} mA", 10)
        assert state["limits"]["permanent_ma"] == limit_ma and state["requested"]["current_ma"] == limit_ma, state
        _wait_sim_amps(charging, float(amps))
    # Above the installer maximum: refused with the bound, and no frame follows.
    start = len(_log(charging))
    status, doc = _post(charging, PERMANENT_LIMIT, {"limit_ma": 20_000})
    assert status == 422 and doc["error"]["code"] == "limit_out_of_range" and doc["error"]["max_ma"] == INSTALLER_MAX_MA, doc
    time.sleep(6)  # the link refreshes the current every ~5 s: a wrong value would show by then
    amps_sent = [int(b.split()[1]) for _, b in _tx_frames(_console_from(charging, mark)) if b.startswith("SC ")]
    assert amps_sent and max(amps_sent) <= INSTALLER_MAX_MA // 1000, f"a current above the maximum was written: {amps_sent}"
    assert _state(charging["port"])["limits"]["permanent_ma"] == 16_000


# ---- scenario 4 (the half the smoke test lacks): no false stop --------------------------------------------------

def test_scenario_controller_reboot_mid_charge_is_no_false_stop(charging):
    """Scenario 4, "no false stop" (the resync order and the re-sent target are
    `test_smoke_chain.py::test_scenario_controller_reboot_target_resent_before_gv`): an `$AB` injected by the relay
    while a vehicle charges. Nova resyncs, never writes `$FS` or `$FE`, never reports `paused`, `disconnected` or a
    fault, the simulator keeps charging, and the status is `charging` again once the link is up."""
    start, relay_start = _marks(charging)
    assert _control(charging["relay_ctl"], "reboot") == "ok"
    seen = []

    def resynced() -> bool:
        state = _state(charging["port"])
        seen.append((state["link"], state["status"]["kind"]))
        frames = [b for _, b in _tx_frames(_console_from(charging, start))]
        return "GS" in frames and state["link"] == "up" and state["status"]["kind"] == "charging"

    wait_until(resynced, timeout_s=40, what="the resync to charging", step_s=0.5)
    assert "EVSE→ESP injected $AB " in _relay_text(charging, relay_start), "the relay never injected the $AB"
    frames = [b for _, b in _tx_frames(_console_from(charging, start))]
    assert "GV" in frames, frames
    assert "FS" not in frames and "FE" not in frames, f"a run-state frame after the reboot: {frames}"
    assert {k for _, k in seen} <= {"charging", "unknown"}, f"a false stop was reported: {sorted(set(seen))}"
    assert _sim_amps(charging) > 0, "the simulator stopped charging"


# ---- scenario 7: dropped, corrupted and garbage frames ----------------------------------------------------------

def _relay_frames(text: str) -> list[tuple[int, str, str, str]]:
    return [(int(m.group(1)), m.group(2), m.group(3), m.group(4)) for m in _RELAY_LINE.finditer(text)]


def _request_of(frames: list[tuple[int, str, str, str]], at: int) -> tuple[int, str]:
    """(ms, body without its seq id) of the command Nova sent last before frame `at`."""
    for ms, direction, _, raw in reversed(frames[:at]):
        if direction == "ESP→EVSE" and raw.startswith("$"):
            return ms, _SEQ.sub("", raw.split("^", 1)[0])
    raise AssertionError("no request before the damaged reply")


def _assert_retried(unit, relay_start: int, damaged) -> None:
    """The reply `damaged` (a predicate on a relay line) was lost or unreadable: after the reply timeout Nova wrote
    the same request again (a new seq id), and the first reply to it was read. A failed `$GS` is the exception: the
    link waits `STATE_READ_RETRY_MS` after the timeout before the next `$GS` and sends other due polls meanwhile
    (crates/rapi `link::state_read_failed`), so the retry is the next `$GS`, not the next frame."""
    def find():
        frames = _relay_frames(_relay_text(unit, relay_start))
        for i, (_, direction, kind, raw) in enumerate(frames):
            if direction == "EVSE→ESP" and damaged(kind, raw):
                return frames, i
        return None

    frames, at = wait_until(find, timeout_s=15, what="the damaged reply in the relay log", step_s=0.2)
    asked_ms, request = _request_of(frames, at)

    state_read = request == "$GS"
    earliest_ms = REPLY_TIMEOUT_MS + (STATE_READ_RETRY_MS if state_read else 0)

    def retry():
        later = _relay_frames(_relay_text(unit, relay_start))
        after = [f for f in later if f[0] > asked_ms and f[1] == "ESP→EVSE" and f[3].startswith("$")]
        if state_read:
            after = [f for f in after if _SEQ.sub("", f[3].split("^", 1)[0]) == request]
        return after[0] if after else None

    again = wait_until(retry, timeout_s=earliest_ms / 1000 + 8, what="Nova's next frame after the damaged reply",
                       step_s=0.2)
    again_body = _SEQ.sub("", again[3].split("^", 1)[0])
    print(f"damaged reply to `{request}`; {'next `$GS`' if state_read else 'next frame'} `{again_body}` "
          f"after {again[0] - asked_ms} ms")
    assert again_body == request, f"Nova did not retry `{request}`: its next frame was `{again_body}`"
    assert again[0] - asked_ms >= earliest_ms - 400, f"retried after {again[0] - asked_ms} ms, before {earliest_ms} ms"


def _assert_link_undisturbed(unit, console_start: int, replies_wanted: int = 3) -> None:
    """After a fault: Nova kept decoding replies, the link never went down or resynced, nothing restarted."""
    def decoded():
        return len(_RX_OK.findall(_console_from(unit, console_start))) >= replies_wanted + 1

    wait_until(decoded, timeout_s=20, what="replies decoded after the fault", step_s=0.5)
    text = _console_from(unit, console_start)
    assert "Link(Down)" not in text and "Link(Syncing)" not in text, "the fault took the link down"
    assert BANNER not in text and "panicked" not in text and "Guru Meditation" not in text, "the firmware restarted"
    s = _state(unit["port"])
    assert s["link"] == "up" and s["status"]["kind"] == "charging", s


def test_scenario_bad_frames(charging):
    """Scenario 7: a dropped reply, a reply with a bad checksum, a garbage fragment with control bytes ahead of the
    next reply, and an over-long line of junk each leave the link up (no `Down`, no resync, no restart, no panic) with
    replies decoded afterwards. The first two are visible in the relay log (the dropped frame, a reply whose
    checksum does not verify) and Nova answers each with the same request again after the 2 s reply timeout; the
    two garbage injections are visible in Nova's own console (the raw line it read)."""
    # 1. A dropped reply.
    start, relay_start = _marks(charging)
    assert _control(charging["relay_ctl"], "drop 1") == "ok"
    _assert_retried(charging, relay_start, lambda kind, raw: kind == "dropped" and raw.startswith("$OK"))
    _assert_link_undisturbed(charging, start)

    # 2. A reply with a bad checksum.
    start, relay_start = _marks(charging)
    assert _control(charging["relay_ctl"], "corrupt-next") == "ok"
    _assert_retried(charging, relay_start, lambda kind, raw: kind == "forwarded" and raw.startswith("$OK")
                    and not _xor_ok(raw.rstrip("\\r")))
    _assert_link_undisturbed(charging, start)

    # 3. Garbage with control bytes, no line end, ahead of the next reply.
    start, _ = _marks(charging)
    junk = b"\xff\x00abc$GS\x01"
    assert _control(charging["relay_ctl"], f"garbage esp {junk.hex()}") == "ok"
    wait_until(lambda: "\\xff\\x00abc$GS\\x01" in _console_from(charging, start), timeout_s=10,
               what="the garbage in Nova's console", step_s=0.2)
    _assert_link_undisturbed(charging, start)

    # 4. An over-long line of junk (300 bytes, far above any frame), no line end.
    start, _ = _marks(charging)
    assert _control(charging["relay_ctl"], f"garbage esp {(b'x' * 300).hex()}") == "ok"
    wait_until(lambda: "xxxxxxxx" in _console_from(charging, start), timeout_s=10,
               what="the long junk in Nova's console", step_s=0.2)
    _assert_link_undisturbed(charging, start)
    # No byte was lost between the UART reader and the control turn (a loss logs "dropping to the next line end").
    assert "dropping to the next line end" not in _log(charging)


# ---- scenario 6: RAPI link cut 10 s and 90 s -------------------------------------------------------------------

def _down_to_resync(console: str) -> tuple[list[str], list[str]]:
    """From a console segment: (frames Nova wrote from `Link(Down)` to the resync's `$GS`, frames after that `$GS`
    up to the next 3 frames of the target)."""
    down = console.find("Link(Down)")
    assert down >= 0, "the link never went down"
    frames = [b for _, b in _tx_frames(console[down:])]
    assert "GS" in frames, f"no resync after the cut: {frames[:20]}"
    gs = frames.index("GS")
    return frames[:gs + 1], frames[gs + 1:gs + 6]


def _cut(unit, seconds: int, limit_during_ma: int | None) -> dict:
    start, relay_start = _marks(unit)
    before = _relay_state(unit)
    assert _control(unit["relay_ctl"], f"cut {seconds}") == "ok"
    down = _wait_state(unit, lambda s: s["link"] == "down", "the link down", 30, step_s=0.5)
    # "controller marked unavailable": no status, the last measurement shown stale.
    assert down["status"]["kind"] == "unknown", down
    # `voltage_mv` is the effective grid voltage (m2-grid-voltage D4, spec local-api): it is stale only when
    # Nova's own snapshot is outdated, never because the controller link is down, so it is excluded here;
    # `voltage_source` is a plain string, not a measurement.
    shown = [m for k, m in down["measurements"].items() if isinstance(m, dict) and k != "voltage_mv"]
    assert shown and all(m["stale"] for m in shown), down["measurements"]
    voltage = down["measurements"].get("voltage_mv")
    assert voltage is not None and not voltage["stale"], down["measurements"]
    posted = None
    if limit_during_ma is not None:
        posted = _post(unit, PERMANENT_LIMIT, {"limit_ma": limit_during_ma})
        assert posted[0] == 200, posted  # accepted while down, applied at the resync (m1-api-v1 "failure modes")
    return {"start": start, "relay_start": relay_start, "before": before}


def _recovered(unit, cut: dict, expected_amps: int) -> tuple[list[str], list[str]]:
    _wait_state(unit, lambda s: s["link"] == "up" and s["status"]["kind"] == "charging", "the link back up", 150)
    console = _console_from(unit, cut["start"])
    to_resync, after = _down_to_resync(console)
    # Only reads and the resync's own configuration while it was down or syncing: no current, run or boot-lock frame,
    # and no pulse (the cut is the controller's, and Nova never sends a target before the resync completes).
    assert {b.split(" ")[0] for b in to_resync} <= {"GV", "GY", "SY", "SV", "GE", "GC", "GS"}, to_resync
    assert "SC" not in {b.split(" ")[0] for b in to_resync} and "FE" not in to_resync and "FS" not in to_resync, to_resync
    assert after and after[0] == f"SC {expected_amps} V", f"first target after the resync: {after}"
    return to_resync, after


def test_scenario_link_cut_10s(charging):
    """Scenario 6, 10 s: the relay cuts both directions. The link goes down (state `link: down`, status unknown, the
    last measurements stale), a limit change is accepted meanwhile (200) and only applied at the resync: Nova writes
    only `$GV` probes while down, then the resync, then `$SC 12 V` (the limit chosen during the cut) and the
    simulator applies 12 A. The relay's heartbeat (30 s) is not tripped by 10 s. Then the unit goes back to 16 A."""
    cut = _cut(charging, 10, 12_000)
    _recovered(charging, cut, 12)
    _wait_sim_amps(charging, 12.0)
    console = _console_from(charging, cut["start"])
    down = console.find("Link(Down)")
    answered = _RX_OK.search(console, down)  # the first reply after the cut ends the probing
    assert answered, "no reply after the cut"
    probes = [b for _, b in _tx_frames(console[down:answered.start()])]
    assert probes and set(probes) == {"GV"}, f"frames written while the link was down: {probes}"
    assert "HeartbeatMissed" not in console, "a 10 s cut tripped the 30 s heartbeat"
    assert _relay_state(charging)["hb_expired"] == cut["before"]["hb_expired"], "the relay's heartbeat expired"
    assert _post(charging, PERMANENT_LIMIT, {"limit_ma": 16_000})[0] == 200
    _wait_sim_amps(charging, 16.0)


def test_scenario_link_cut_90s(charging):
    """Scenario 6, 90 s: no pulse reaches the controller for longer than its 30 s heartbeat interval, so the relay's
    controller model falls back to 6 A (an `EVENT heartbeat expired` in its log and the simulator at 6 A while the
    link is still cut), and Nova reports the missed heartbeat once it is back (`HeartbeatMissed { while_away: true }`).
    After the cut the link resyncs, re-sends the target and the simulator is back at 16 A. The fallback is the
    relay's model of the controller (L2): real heartbeat timing is L3."""
    cut = _cut(charging, 90, None)
    _wait_sim_amps(charging, 6.0, timeout_s=70)  # the fallback, seen on the simulator while the link is cut
    relay = _relay_text(charging, cut["relay_start"])
    assert "EVENT heartbeat expired" in relay, "the relay's heartbeat never expired"
    _recovered(charging, cut, 16)
    assert "HeartbeatMissed { while_away: true }" in _console_from(charging, cut["start"]), "the missed heartbeat was not reported"
    _wait_sim_amps(charging, 16.0)


# ---- scenario 5: Nova reboot mid-session, through --control-tcp --------------------------------------------------

def test_scenario_nova_reboot_mid_charge(request):
    """Scenario 5: `reset` on esp-emu's `--control-tcp` while a vehicle charges (the chip restarts, the controller and
    the vehicle do not). With a permanent limit of 12000 mA stored first (the flash survives the reset: a `config:
    User Loaded` and a state showing 12000 mA after it, the record of esp-emu keeping flash across a reset), the new
    boot reports status unknown until its resync completes, then charging; it never writes `$FS`, `$FE` or `$SB`
    for the resync (the charge is not assumed stopped), the simulator never leaves 16 A or 12 A for 0, and the
    limit in force is the stored one, applied as `$SC 12 V`."""
    workdir = _artifacts("nova-reboot")
    with chain_unit(_image(), workdir, emu_timeout="900s") as unit:
        _wait_state(unit, lambda s: s["status"]["kind"] == "charging" and s["link"] == "up", "the charge to start",
                    CHARGE_WAIT_S)
        start = len(_log(unit))
        status, doc = _post(unit, PERMANENT_LIMIT, {"limit_ma": 12_000})
        assert status == 200, (status, doc)
        # A limit-only change is stored within 30 s (m1-config "Settings survive a restart").
        wait_until(lambda: "config: UserStored" in _console_from(unit, start), timeout_s=45,
                   what="the user record stored", step_s=0.5)
        _wait_sim_amps(unit, 12.0)
        before = _state(unit["port"])["energy"]["session_wh"]
        banners = _log(unit).count(BANNER)
        relay_start = len(_relay_text(unit))
        assert _control(unit["emu_ctl"], "reset") == "ok"
        wait_until(lambda: _log(unit).count(BANNER) > banners, timeout_s=60, what="the chip to restart", step_s=0.5)
        amps_seen = [_sim_amps(unit)]

        def charging_again() -> dict | None:
            amps_seen.append(_sim_amps(unit))
            state = _state(unit["port"])
            return state if state["link"] == "up" and state["status"]["kind"] == "charging" else None

        state = wait_until(charging_again, timeout_s=90, what="the link up and charging after the restart", step_s=1.0)
        boot = _log(unit)
        boot = boot[boot.rfind(BANNER):]
        events = [text for _, text in _event_lines(boot)]
        assert "config: User Loaded" in boot and "Unreadable" not in boot, boot[:1500]
        statuses = [e for e in events if e.startswith("Status(")]
        assert statuses[:1] == ["Status(Unknown)"] and "Status(Charging)" in statuses, statuses
        assert state["limits"]["permanent_ma"] == 12_000, f"the stored limit did not survive the reset: {state['limits']}"
        _wait_sim_amps(unit, 12.0)
        assert min(amps_seen) > 0, f"the simulator stopped charging across the reset: {amps_seen}"
        frames = [b for _, b in _tx_frames(boot)]
        assert frames[0] == "GV" and "SC 12 V" in frames, frames[:20]
        assert not {"FS", "FE", "SB"} & set(frames[:frames.index("SC 12 V") + 1]), \
            f"a run-state or boot-lock frame in the resync: {frames[:20]}"
        assert "FS" not in frames, "Nova paused a charge it had not stopped"
        assert "$AB" not in _relay_text(unit, relay_start), "the controller was rebooted too"
        # No meter save happened in this unit (a periodic save is 300 s of charging apart), so the restarted meter
        # starts again from the record it has: the figures are only recorded here. `test_energy_meter.py` checks the
        # session across a restart against a save (m2-phases-energy-meter 6.2).
        after = _state(unit["port"])["energy"]["session_wh"]
        print(f"reset: records survived (permanent {state['limits']['permanent_ma']} mA), energy {before} -> {after} Wh, "
              f"first frames {frames[:8]}")


# ---- m1-api-v1 8.5 (change task 8.4): two installer PUTs while the charging core is stalled -----------------------

INSTALLER_LIMITS = "/api/v1/installer/limits"
_INSTALLER_STORED = re.compile(r"^\s*(\d+) INFO +\S+: config: InstallerStored \{[^}]*max_ma: (\d+),", re.M)


def _put_limit(unit, auth: dict, max_ma: int) -> tuple[int, dict | None]:
    status, _, doc = http_request(unit["port"], "PUT", INSTALLER_LIMITS, headers={**JSON, **auth},
                                  body=json.dumps({"max_current_ma": max_ma, "phases": 1}).encode(), timeout=20)
    return status, doc


def test_scenario_two_installer_puts_with_a_stalled_core():
    """Spec `local-api` "Two PUTs with a stalled core" (m1-api-v1 8.5, change task 8.4). The unit starts at an
    installer maximum and user limit of 32000 mA and charges at 32 A (`$SC 32 V` is on the wire every few seconds).
    The control turn is stalled (`POST /debug/stall`, 7 s); an installer PUT of 28000 mA from one session and a PUT of
    16000 mA from a second session are both stored and answered 504 `stored_apply_pending`; when the loop resumes the
    charger applies 16000 mA: no `$SC 32 V` or `$SC 28 V` is written after the 16000 mA record was stored (the console
    order of the `config` task's verdict and the frames), 28000 mA never reaches the controller, the state, `GET
    installer/limits` and the simulator all say 16000 mA / 16 A and stay there. The older value could land after the
    newer one only if the applier kept a stale value or the first turn after the stall sent the cached target before
    applying the installer change: this test sees both."""
    with chain_unit(_image(), _artifacts("installer-stall"), emu_timeout="600s", limit_ma=32_000) as unit:
        port = unit["port"]
        _wait_state(unit, lambda s: s["status"]["kind"] == "charging" and s["limits"]["permitted_ma"] == 32_000,
                    "charging at 32000 mA", CHARGE_WAIT_S)
        _wait_sim_capacity(unit, 32)
        second = _login(port)
        status, _, doc = http_request(port, "POST", "/debug/stall", headers=JSON, body=b'{"ms": 7000}')
        assert status == 200, (status, doc)
        time.sleep(0.5)  # the turn wakes on its pending signal and enters the stall at its step 9
        first = _put_limit(unit, unit["auth"], 28_000)
        assert (first[0], first[1]["error"]["code"]) == (504, "stored_apply_pending"), first
        newer = _put_limit(unit, second, 16_000)
        assert (newer[0], newer[1]["error"]["code"]) == (504, "stored_apply_pending"), newer
        assert "control: stall over" not in _log(unit)[_log(unit).rfind("control: stalling"):], \
            "the stall ended before both PUTs were answered: nothing tested"
        wait_until(lambda: "control: stall over" in _log(unit), timeout_s=20, what="the stall to end", step_s=0.5)
        stored = {int(m.group(2)): int(m.group(1)) for m in _INSTALLER_STORED.finditer(_log(unit))}
        assert 16_000 in stored and 28_000 in stored, f"both PUTs should have been stored: {stored}"

        state = _wait_state(unit, lambda s: s["limits"]["installer_max_ma"] == 16_000, "the state at 16000 mA", 15)
        assert state["limits"]["permitted_ma"] == 16_000, state["limits"]
        seen = set()
        for _ in range(10):
            seen.add(_state(port)["limits"]["installer_max_ma"])
            time.sleep(0.5)
        assert seen == {16_000}, f"the installer maximum moved after the newer value was applied: {seen}"
        status, _, doc = http_request(port, "GET", INSTALLER_LIMITS, headers=second)
        assert (status, doc["max_current_ma"]) == (200, 16_000), (status, doc)
        _wait_sim_capacity(unit, 16)

        frames = _tx_frames(_log(unit))
        sc = [(ms, b) for ms, b in frames if b.startswith("SC ")]
        assert any(b == "SC 32 V" and ms < stored[16_000] for ms, b in sc), "the unit never ran at 32 A before the PUTs"
        stale = [(ms, b) for ms, b in sc if ms >= stored[16_000] and b in ("SC 32 V", "SC 28 V")]
        assert not stale, f"an older maximum was written after the 16000 mA record was stored: {stale}"
        assert not [b for _, b in sc if b == "SC 28 V"], "the superseded 28000 mA reached the controller"
        assert sc[-1][1] == "SC 16 V", f"the last current frame is {sc[-1]}"
        print(f"stored at {stored}, `$SC` frames after the 16000 mA record: {[b for ms, b in sc if ms >= stored[16_000]][:4]}")
