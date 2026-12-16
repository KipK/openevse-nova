"""L2: the console `$FR` and the console under load (change m1-debug-console, task 5.3; spec `debug-console`
"Controller restart only without a charge" and "Console commands share the link", design D5 "`$FR` path" and
"Starvation bound", "Single core", D9), once per core layout: the `test` image (dual) and the same image built
`force-single-core` (both tasks on one core, the control executor above the network one, design D5 and m1-firmware-
integration D16).

Chain: `test_reset.chain_unit` (a commissioned 16 A, claimed unit with a vehicle asking for charge, the simulator
behind nova-rapi-relay `--augment`), one chain per layout and module. In order, each layout:
- `scenario_restart_refused_while_charging`: simulator in state C, `$FR` is 409 `charging` and no `$FR` frame reaches
  the relay;
- `scenario_console_flood_does_not_starve_the_link`: 60 guest seconds of console reads back to back (one client, each
  read sent as soon as the last answer arrives; a second client spinning on 503 `busy` made 100 requests a second, slowed
  esp-emu to 0.2 guest s per host s and so made the relay's host-clock heartbeat expire, which proves nothing about Nova)
  with a stream subscriber receiving console messages
  and two user-limit decreases in the middle of it. From the relay's frame log (host milliseconds, normalised by
  esp-emu's measured pace): console exchanges per second and their closest spacing, the longest gap between two
  pulses and two `$GG` polls, and the time from each limit decrease to Nova's `$SC` (L1 bound: one reply timeout,
  2000 ms; `link_console_props.rs`, 2.4), against a 30 s window of the same unit with no flood and no subscriber;
  `/debug/stats` for the worst RAPI gap, round trip and the longest core-0 executor lag (the nearest figure to the
  network task's cost per console message: `/debug/stats` has no per-message time);
- `scenario_restart_while_idle`: no vehicle charging, `$FR` is answered `ok` once the controller's `$AB` arrives
  (within 10 s), and the link's reboot handling runs (the target re-sent, the resync `$GV ... $GE ...`, `$SB` last).
  The simulator itself emits no `$AB` after `$FR` (its `evse.reset()` returns `$OK` and clears the session counters;
  `send_boot_notification` is only called at start): measured on 2026-12-16 as outcome `unconfirmed` after exactly
  10 s with no `$AB` at the relay. The relay's `--augment` therefore answers a `$FR` with a simulated reboot
  (`$AB 00 8.2.3` after `--fr-boot-delay`, 5 s) as the controller source does at about 4.5 to 9 s; the time to `$AB`
  measured here is that delay, a property of the relay, not of a controller (L3, task 6.3).

L2 only: esp-emu does not model cycles, so the timing figures bound nothing on silicon; the classic ESP32 and the real
controller are L3. A manual local run, about 8 minutes per layout; the flood is excluded from `ci-run.sh` like the
other soaks only by length (it is one minute): set `NOVA_L2_FLOOD_S` to shorten it for a code-path trial, which fails
unless `NOVA_L2_TRIAL=1` says so (a shortened run is never the scenario). Switched on by NOVA_L2_HTTP=1,
NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1, esp32s3 only; the single-core layout needs NOVA_L2_SINGLE_IMAGE. Logs in
`artifacts/console-load/<layout>/`.
"""
import json
import os
import re
import threading
import time
from collections import Counter
from pathlib import Path

import pytest

from console_support import (JSON, ConsoleReader, RelayClock, api, bodies, command, emu_log, exchanges, plug_and_charge,
                             relay_len, relay_text, sim, state, stats, stats_reset, toggle, try_state, wait_kind)
from test_http import wait_until
from test_reset import CHARGE_WAIT_S, chain_unit
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

SPEC_FLOOD_S = 60
FLOOD_S = int(os.environ.get("NOVA_L2_FLOOD_S", str(SPEC_FLOOD_S)))  # guest seconds
TRIAL = os.environ.get("NOVA_L2_TRIAL") == "1"
BASELINE_S = 30
PERMANENT_LIMIT = "/api/v1/commands/permanent-limit"
REPLY_TIMEOUT_MS = 2000
PULSE_MS = 10_000
PACE_RANGE = (0.25, 4.0)


@pytest.fixture(scope="module", params=["dual", "single"])
def unit(request):
    env = "NOVA_L2_IMAGE" if request.param == "dual" else "NOVA_L2_SINGLE_IMAGE"
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "console-load" / \
        request.param
    with chain_unit(Path(os.environ.get(env, "")), workdir, emu_timeout="1800s") as u:
        wait_kind(u, "charging", CHARGE_WAIT_S, "the charge to start")
        want = {"dual": "cores: Dual", "single": "cores: Single"}[request.param]
        assert want in emu_log(u), f"the console never named the {want} layout"
        u.update(layout=request.param, clock=RelayClock(u))
        yield u


def _relay_state(unit) -> dict[str, str]:
    reply = _control(unit["relay_ctl"], "state")
    assert reply.startswith("ok "), reply
    return dict(kv.split("=", 1) for kv in reply[3:].split())


def _charging(unit) -> None:
    if try_state(unit)["status"]["kind"] == "disconnected":
        plug_and_charge(unit)
    wait_kind(unit, "charging", 120, "the charge")


def test_scenario_restart_refused_while_charging(unit):
    """With the simulator in state C, a console `$FR` is 409 `command_refused` `charging` and no `$FR` frame is
    written."""
    toggle(unit, True)
    assert sim(unit, "/api/evse/status", "GET")["state"] == 3, "the simulator is not in state C"
    offset = relay_len(unit)
    status, doc = command(unit, "$FR")
    assert (status, doc["error"]["code"], doc["error"]["reason"]) == (409, "command_refused", "charging"), (status, doc)
    time.sleep(3)
    assert "FR" not in bodies(relay_text(unit, offset))


class Flood:
    """Console reads back to back from `clients` threads until `stop()`; counts what each answer was."""

    def __init__(self, unit, clients: int = 1):
        self.unit, self.halt = unit, threading.Event()
        self.answers: Counter = Counter()
        self.threads = [threading.Thread(target=self._run, daemon=True) for _ in range(clients)]

    def _run(self) -> None:
        while not self.halt.is_set():
            try:
                status, doc = command(self.unit, "$GE", timeout=30)
            except OSError as e:
                self.answers[f"error {type(e).__name__}"] += 1
                time.sleep(0.2)
                continue
            self.answers[f"{status} {(doc.get('error') or {}).get('code') or doc.get('outcome')}"] += 1

    def start(self) -> None:
        for t in self.threads:
            t.start()

    def stop(self) -> None:
        self.halt.set()
        for t in self.threads:
            t.join(timeout=40)


def _decrease(unit, to_ma: int) -> float:
    """A user limit decrease: the milliseconds (relay clock) from the POST to Nova's `$SC <to> V` at the relay."""
    amps = to_ma // 1000
    offset = relay_len(unit)
    sent = time.monotonic()
    assert api(unit, "POST", PERMANENT_LIMIT, {"limit_ma": to_ma})[0] == 200
    frame = wait_until(lambda: next((e for e in exchanges(relay_text(unit, offset)) if e["body"] == f"SC {amps} V"), None),
                       timeout_s=15, what=f"Nova's `$SC {amps} V`", step_s=0.1)
    return frame["ms"] - unit["clock"].relay_ms(sent)


def _window_figures(unit, offset: int, pace: float) -> dict:
    """Spacing figures of Nova's frames since `offset`, in guest milliseconds (relay host time times the pace)."""
    frames = exchanges(relay_text(unit, offset))
    out = {}
    for name, body in (("pulse", "SY"), ("gg", "GG"), ("console_exchange", "GE")):
        stamps = [e["ms"] for e in frames if e["body"] == body]
        gaps = [(b - a) * pace for a, b in zip(stamps, stamps[1:])]
        out[name] = {"count": len(stamps), "gap_worst_ms": round(max(gaps)) if gaps else None,
                     "gap_best_ms": round(min(gaps)) if gaps else None}
    return out


def test_scenario_console_flood_does_not_starve_the_link(unit):
    """Console reads back to back for 60 s during a simulated charge: at most one console exchange per second,
    heartbeat pulses keep their interval, and a user limit decrease is written within one reply timeout (the L1
    bound), from the relay's timestamps."""
    if FLOOD_S < SPEC_FLOOD_S and not TRIAL:
        pytest.fail(f"NOVA_L2_FLOOD_S={FLOOD_S} is shorter than the scenario's {SPEC_FLOOD_S} s: set NOVA_L2_TRIAL=1")
    toggle(unit, True)
    _charging(unit)
    layout = unit["layout"]
    relay_before = _relay_state(unit)

    # The same unit, no flood and no subscriber, for the reference figures; one limit decrease without a flood.
    stats_reset(unit)
    base_offset, base_from, base_host_from = relay_len(unit), stats(unit)["uptime_ms"], time.monotonic()
    base_decrease_ms = _decrease(unit, 14_000)
    time.sleep(BASELINE_S)
    base = stats(unit)
    base_guest_s = (base["uptime_ms"] - base_from) / 1000
    base_window = _window_figures(unit, base_offset, base_guest_s / (time.monotonic() - base_host_from))

    # The flood, with a subscriber receiving console messages.
    reader = ConsoleReader(unit["port"])
    reader.start()
    wait_until(lambda: reader.message_count() > 0, timeout_s=20, what="a console message")
    stats_reset(unit)
    offset = relay_len(unit)
    first = stats(unit)
    host_from = time.monotonic()
    flood = Flood(unit)
    flood.start()
    decreases: list[float] = []
    plan = [(FLOOD_S * 1 / 3, 12_000), (FLOOD_S * 2 / 3, 10_000)]
    last = first
    try:
        while True:
            time.sleep(1)
            assert unit["emu"].poll() is None, "esp-emu exited during the flood"
            guest_s = (last["uptime_ms"] - first["uptime_ms"]) / 1000
            if plan and guest_s >= plan[0][0]:
                decreases.append(_decrease(unit, plan.pop(0)[1]))
            try:
                last = stats(unit)
            except (AssertionError, OSError):
                continue  # shed under load: the next second
            if (last["uptime_ms"] - first["uptime_ms"]) >= FLOOD_S * 1000:
                break
            assert time.monotonic() - host_from < FLOOD_S / PACE_RANGE[0] + 60, "the flood did not reach its length"
    finally:
        flood.stop()
        reader.stop()
    host_s = time.monotonic() - host_from
    guest_s = (last["uptime_ms"] - first["uptime_ms"]) / 1000
    pace = guest_s / host_s
    window = _window_figures(unit, offset, pace)
    relay_after = _relay_state(unit)
    text = relay_text(unit, offset)
    ok_answers = sum(n for k, n in flood.answers.items() if k == "200 ok")
    figures = {
        "layout": layout, "guest_s": round(guest_s, 1), "host_s": round(host_s, 1), "pace_guest_per_host": round(pace, 2),
        "answers": dict(flood.answers), "console_exchanges_per_guest_s": round(window["console_exchange"]["count"] / guest_s, 3),
        "console_answers_ok_per_guest_s": round(ok_answers / guest_s, 3),
        "window": window, "baseline_window": base_window, "baseline_guest_s": round(base_guest_s, 1),
        "decrease_to_frame_ms": {"no_flood": round(base_decrease_ms), "in_flood": [round(d) for d in decreases]},
        "messages_received": len(reader.messages), "reader_reconnects": reader.reconnects,
        "stats_flood": {"rapi_gap_worst_ms": last["rapi"]["gap_worst_ms"],
                        "rapi_round_trip_worst_ms": last["rapi"]["round_trip_worst_ms"],
                        "core0_lag_worst_us": last["flash"]["core0_lag_worst_us"],
                        "stuck_turns": last["control"]["stuck_turns"], "snapshot_age_worst_ms": last["snapshot_age_worst_ms"],
                        "heap_min_free": last["heap"]["min_free"], "stack": last["stack"]},
        "stats_baseline": {"rapi_gap_worst_ms": base["rapi"]["gap_worst_ms"],
                           "rapi_round_trip_worst_ms": base["rapi"]["round_trip_worst_ms"],
                           "core0_lag_worst_us": base["flash"]["core0_lag_worst_us"]},
        "relay": {"hb_expired_before_after": [relay_before["hb_expired"], relay_after["hb_expired"]],
                  "hb_trigger_after": relay_after["hb_trigger"]},
        "trial": FLOOD_S < SPEC_FLOOD_S,
    }
    (unit["workdir"] / "flood-figures.json").write_text(json.dumps(figures, indent=2) + "\n")
    print(f"console flood figures ({layout}): {json.dumps(figures)}")
    reader.check()

    # The flood was real and the chain ran at a pace the figures can use.
    assert PACE_RANGE[0] <= pace <= PACE_RANGE[1], figures
    assert ok_answers >= guest_s * 0.5, f"too few console reads answered: {figures}"
    assert len(reader.messages) >= guest_s * 0.8, f"the subscriber got too few console messages: {figures}"
    assert last["uptime_ms"] > first["uptime_ms"] and relay_after["hb_expired"] == relay_before["hb_expired"], figures
    # At most one console exchange per second, and no two closer than the 1000 ms after the previous one ended.
    assert (window["console_exchange"]["count"] - 1) / guest_s <= 1.0, figures  # n frames make n - 1 intervals
    assert window["console_exchange"]["gap_best_ms"] >= 950, figures
    # Pulses keep their interval, the polls keep theirs, the heartbeat never expired, the charge went on.
    assert window["pulse"]["count"] >= int(guest_s * 1000 / PULSE_MS) - 1, figures
    assert window["pulse"]["gap_worst_ms"] <= PULSE_MS + REPLY_TIMEOUT_MS, figures
    assert window["gg"]["gap_worst_ms"] < REPLY_TIMEOUT_MS, figures
    assert "EVENT heartbeat expired" not in text and relay_after["hb_trigger"] == "0", figures
    bodies_seen = bodies(text)
    assert not {"FS", "FE"} & set(bodies_seen), f"the charge was paused or resumed during the flood: {bodies_seen}"
    assert try_state(unit)["status"]["kind"] == "charging"
    # A user limit decrease is written within one reply timeout (L1 bound), flood or not.
    assert len(decreases) == 2 and max(decreases + [base_decrease_ms]) <= REPLY_TIMEOUT_MS, figures
    assert 0 < last["rapi"]["gap_worst_ms"] < REPLY_TIMEOUT_MS and last["control"]["stuck_turns"] == 0, figures
    api(unit, "POST", PERMANENT_LIMIT, {"limit_ma": 16_000})


def test_scenario_restart_while_idle(unit):
    """No vehicle charging: a console `$FR` is answered `ok` when the controller's `$AB` arrives within 10 s, and Nova
    re-sends its target, resyncs and releases the boot lock last (`$SB` after `$GV`). The time from the `$FR` frame to
    the `$AB` line is recorded (the relay's `--fr-boot-delay`, 5 s: the simulator emits no `$AB`)."""
    toggle(unit, True)
    api(unit, "POST", PERMANENT_LIMIT, {"limit_ma": 16_000})
    _charging(unit)
    sim(unit, "/api/ev/disconnect")
    wait_kind(unit, "disconnected", 30)
    reader = ConsoleReader(unit["port"])
    reader.start()
    wait_until(lambda: reader.message_count() > 0, timeout_s=20, what="a console message")
    try:
        mark, offset = reader.mark(), relay_len(unit)
        began = time.monotonic()
        status, doc = command(unit, "$FR", timeout=30)
        took = time.monotonic() - began
        assert (status, doc["outcome"], doc["effect"]) == (200, "ok", "restored"), (status, doc)
        wait_until(lambda: any("RX $AB 00" in line for line in reader.since(mark)), timeout_s=10,
                   what="the `$AB` line on the stream")
        lines = reader.since(mark)
        tx = next(int(m[1]) for line in lines if (m := re.search(r"rapi: (\d+) TX \$FR ", line)))
        rx = next(int(m[1]) for line in lines if (m := re.search(r"rapi: (\d+) RX \$AB 00 ", line)))
        print(f"{unit['layout']}: `$FR` TX at {tx} ms, `$AB` RX at {rx} ms (guest): {rx - tx} ms; the answer took {took:.1f} s")
        assert 0 < rx - tx <= 10_000
        wait_until(lambda: {"GV", "GE", "SB"} <= set(bodies(relay_text(unit, offset))), timeout_s=60,
                   what="the resync after the reboot")
        after = bodies(relay_text(unit, offset))
        ab_at = re.search(r"^\s*(\d+) EVENT simulated controller reboot after \$FR", relay_text(unit, offset), re.M)
        assert ab_at, "the relay's reboot after `$FR` is not in its log"
        resync = [e["body"] for e in exchanges(relay_text(unit, offset)) if e["ms"] > int(ab_at.group(1))]
        print(f"after the `$AB`: {resync[:30]}")
        assert "GV" in resync and "SB" in resync and resync.index("SB") > resync.index("GV"), resync
        assert after.count("FR") == 1, after
    finally:
        reader.stop()
        plug_and_charge(unit)
        wait_kind(unit, "charging", 120, "the charge after the restart")
