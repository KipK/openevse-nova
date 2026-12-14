"""L2: the charging core under HTTP and WebSocket load (change m1-firmware-integration, task 7.3, design D6; spec
`firmware-runtime` "HTTP flood during a charge" and, forced single core, "Single-core layout on a chip with the errata";
the `m1-api-v1` command-path obligation for the two bounds below).

Chain: `test_reset.chain_unit` (simulator behind nova-rapi-relay `--augment`, esp-emu, a commissioned, claimed, mode
Normal unit with a vehicle asking for charge), once per core layout: the `test` image (dual) and the same image built
`force-single-core` (single, design D16). Once the charge runs, `/debug/stats-reset`, then for 300 s of the guest's
own clock: 20 HTTP requests per second (12 `GET /api/v1/state`, 3 `GET /api/v1/info` and 5 command posts in every
20, each on a connection of its own, started on a 20 Hz clock whatever the answers' pace) and 4 WebSocket sessions
on `/api/v1/events`, read to the end.

Oracles, none of them timed by the host clock except where said:
- `/debug/stats` at the end: the worst time inside `Slots::run` under 1 ms, the worst snapshot age at serve time
  (every `GET /api/v1/state` of the flood is one) at most 1000 ms while core 1 runs, the worst gap between two RAPI
  frames under the link's 2000 ms reply timeout, no stuck control turn, the control turns still counting;
- the relay's frame log over the flood: no `$SY` pulse missed (the gap between two pulses under the interval the
  relay's `state` reports, its `hb_expired` unchanged and no `EVENT heartbeat expired`), no gap between two of Nova's
  frames of 2000 ms or more, and no `$FS`, `$FE` or `$AB` (the charge was never paused, resumed or reset);
- the API: every state document the flood received said `charging`, most requests were answered, each of the
  four WebSocket sessions received states (a session Nova ends under overload is reopened and counted, the figures
  say how many ended; one that cannot be reopened fails), and the guest's uptime rose strictly across every
  `/debug/stats` read (a restart would zero the worst-case figures unnoticed).
The command path is exercised too (a quarter of the requests are `POST /api/v1/commands/clear-temporary-limit`, which
reaches `Slots::run` on core 1 without changing the charge or touching the flash): the worst time inside `Slots::run`
is only recorded when a command runs.
The relay's timestamps are the host's monotonic clock and esp-emu's guest clock can run slower or faster than it
(the ratio is printed and bounded below), so the pulse and frame gaps are host-clock figures; the guest's own gap
figure is `rapi.gap_worst_ms`. The figures are printed and written to `figures.json` in the artifacts directory.

L2 only: the emulated chip, cores, UART and network and a simulated controller. The real chip's contention (the
classic ESP32's cache and flash, interrupts of a real radio) is L3 (tasks 9.4 and 1.8). The spec scenario "Station
reconnect during a charge" has no L2 test: esp-emu has no control to drop or power-cycle its access point (its
`--control-tcp` has reset, EN, flash, SD and part commands only, HOST-INTERFACES.md), so it is L3 with task 9.4.

A soak: about 6 minutes of host time per layout at the guest's pace (esp-emu ran 1.0 guest s per host s). A
manual local soak, excluded from every CI job (owner decision 2026-12-11): it runs only with `NOVA_L2_SOAK=1`, which
no workflow and no `ci-run.sh` sets. `NOVA_L2_FLOOD_S` shortens the flood for a code-path trial, and the test fails
unless `NOVA_L2_TRIAL=1` says so (a shortened run is never the scenario).
Switched on by NOVA_L2_HTTP=1 and NOVA_L2_CONTROL=1, esp32s3 only. Logs in `artifacts/isolation/`.
"""
import http.client
import json
import os
import re
import threading
import time
from pathlib import Path

import pytest

from test_hooks import JSON_CT
from test_http import STATION, http_request, wait_until
from test_reset import CHARGE_WAIT_S, _log, _relay_cmds_from, _state, chain_unit
from test_smoke_chain import _control, _relay_events
from ws_client import Closed, WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_SOAK") != "1", reason="NOVA_L2_SOAK not set (manual 5 min soak)"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

SPEC_FLOOD_S = 300  # the spec's 5 minutes
FLOOD_S = int(os.environ.get("NOVA_L2_FLOOD_S", str(SPEC_FLOOD_S)))  # guest seconds
TRIAL = os.environ.get("NOVA_L2_TRIAL") == "1"  # a shortened flood is a code-path trial, never the scenario
RATE_HZ = 20
MAX_IN_FLIGHT = 40
STATS_UNANSWERED_MAX_S = 30  # `/debug/stats` retried once a second: the server sheds it like any other request
WS_RECONNECT_TRIES = 10
WS_CLIENTS = 4  # api::ws::MAX_CLIENTS (m1-web-ui D19, task 3.6; 3 before)
SAMPLE_EVERY_S = 15
REPLY_TIMEOUT_MS = 2000  # rapi::link reply timeout
SLOTS_RUN_BOUND_US = 1000  # m1-api-v1 command-path obligation
SNAPSHOT_AGE_BOUND_MS = 1000
# The flood must really reach Nova: this share of the requests sent has to be answered 200 (under overload the
# server sheds, which is its job: design D12 and the write deadline of `http_socket.rs`).
ANSWERED_MIN = 0.5
# esp-emu's pace against the host: outside this the host-clock figures say little (and the flood rate misleads).
PACE_RANGE = (0.25, 4.0)


@pytest.fixture(params=["dual", "single"])
def charging(request):
    env = "NOVA_L2_IMAGE" if request.param == "dual" else "NOVA_L2_SINGLE_IMAGE"
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "isolation" / \
        request.param
    # esp-emu quits when its --timeout runs out: boot, the 60 s off time, the flood at any pace in range, the margin.
    timeout_s = int(CHARGE_WAIT_S + 4 * FLOOD_S + 300)
    with chain_unit(Path(os.environ.get(env, "")), workdir, emu_timeout=f"{timeout_s}s") as unit:
        wait_until(lambda: _state(unit["port"])["status"]["kind"] == "charging", timeout_s=CHARGE_WAIT_S,
                   what="the charge to start", step_s=2)
        unit["layout"] = request.param
        yield unit


class StatsReads:
    """`/debug/stats` reads, retried once a second while the flood makes the server shed them. A read that stays
    unanswered for STATS_UNANSWERED_MAX_S fails the test; `failed_tries` and the longest `unanswered_s` go in the
    figures (an unanswered window says the HTTP side was starved, not the control side)."""

    def __init__(self):
        self.failed_tries = 0
        self.longest_unanswered_s = 0.0

    def read(self, port: int) -> dict:
        began, last = time.monotonic(), None
        while time.monotonic() - began < STATS_UNANSWERED_MAX_S:
            try:
                status, _, doc = http_request(port, "GET", "/debug/stats", headers=None, timeout=20)
                if status == 200:
                    self.longest_unanswered_s = max(self.longest_unanswered_s, time.monotonic() - began)
                    return doc
                last = (status, doc)
            except (OSError, http.client.HTTPException) as e:
                last = e
            self.failed_tries += 1
            time.sleep(1)
        raise AssertionError(f"/debug/stats unanswered for {STATS_UNANSWERED_MAX_S} s: {last!r}")


def _relay_state(unit) -> dict[str, str]:
    reply = _control(unit["relay_ctl"], "state")
    assert reply.startswith("ok "), reply
    return dict(kv.split("=", 1) for kv in reply[3:].split())


class Flood:
    """A dispatcher that starts one request thread every 1 / RATE_HZ s (a request that is slow or refused never
    delays the next, as with a crowd of clients; at most MAX_IN_FLIGHT at once, the rest counted `dropped`), and
    `WS_CLIENTS` WebSocket readers that reconnect when Nova ends their session, until `stop()`."""

    MIX = ("state",) * 12 + ("info",) * 3 + ("command",) * 5  # per 20 requests

    def __init__(self, port: int):
        self.port = port
        self.halt = threading.Event()
        self.lock = threading.Lock()
        self.sent = 0
        self.dropped = 0
        self.in_flight = 0
        self.answered = 0
        self.statuses: dict[str, int] = {}
        self.kinds: set[str] = set()
        self.latency_ms: list[float] = []
        self.ws_frames = [0] * WS_CLIENTS
        self.ws_states = [0] * WS_CLIENTS
        self.ws_states_since_connect = [0] * WS_CLIENTS
        self.ws_ends: list[list[str]] = [[] for _ in range(WS_CLIENTS)]
        self.ws_lost: list[str | None] = [None] * WS_CLIENTS  # a session that could not be reopened
        self.threads: list[threading.Thread] = []
        self.clients: list[WsClient | None] = [None] * WS_CLIENTS

    def start(self) -> None:
        for i in range(WS_CLIENTS):
            self.clients[i] = WsClient.connect(self.port, host=STATION, timeout=15)
            self.threads.append(threading.Thread(target=self._reader, args=(i,), daemon=True))
        self.threads.append(threading.Thread(target=self._dispatcher, daemon=True))
        self.started = time.monotonic()
        for t in self.threads:
            t.start()

    def stop(self) -> float:
        """End the load; the WebSocket sessions stay open until `close()`. Returns the seconds it ran."""
        self.halt.set()
        for t in self.threads:
            t.join(timeout=30)
        return time.monotonic() - self.started

    def close(self) -> None:
        for c in self.clients:
            if c is not None:
                c.close()

    def _dispatcher(self) -> None:
        due = time.monotonic()
        n = 0
        while not self.halt.is_set():
            time.sleep(max(0.0, due - time.monotonic()))
            due += 1 / RATE_HZ
            kind = self.MIX[n % len(self.MIX)]
            n += 1
            with self.lock:
                self.sent += 1
                if self.in_flight >= MAX_IN_FLIGHT:
                    self.dropped += 1
                    continue
                self.in_flight += 1
            threading.Thread(target=self._request, args=(kind,), daemon=True).start()

    def _request(self, kind: str) -> None:
        began = time.monotonic()
        outcome = "?"
        try:
            if kind == "command":
                # The command path (`Slots::run` on core 1) without touching the charge or the flash: there is no
                # temporary limit to clear, so the controller is not asked anything.
                status, _, doc = http_request(self.port, "POST", "/api/v1/commands/clear-temporary-limit",
                                              headers=JSON_CT, body=b"{}", timeout=20)
            else:
                status, _, doc = http_request(self.port, "GET", f"/api/v1/{kind}", timeout=20)
            outcome = str(status)
            with self.lock:
                if status == 200:
                    self.answered += 1
                    self.latency_ms.append((time.monotonic() - began) * 1000)
                    if kind == "state":
                        self.kinds.add(doc["status"]["kind"])
        except (OSError, ValueError, KeyError, http.client.HTTPException) as e:
            outcome = type(e).__name__
        with self.lock:
            self.statuses[f"{kind}:{outcome}"] = self.statuses.get(f"{kind}:{outcome}", 0) + 1
            self.in_flight -= 1

    def _reader(self, index: int) -> None:
        while not self.halt.is_set():
            client = self.clients[index]
            try:
                opcode, payload = client.recv_frame(timeout=2.0)
            except TimeoutError:
                continue
            except (Closed, OSError) as e:
                # Nova ended the session (under load its writes can miss the 2 s deadline): count it and reopen,
                # so that the load stays at 3 sessions; a session that cannot be reopened ends this reader.
                self.ws_ends[index].append(str(e))
                client.close()
                self.ws_states_since_connect[index] = 0
                for _ in range(WS_RECONNECT_TRIES):
                    try:
                        self.clients[index] = WsClient.connect(self.port, host=STATION, timeout=15)
                        break
                    except (Closed, OSError, AssertionError):
                        time.sleep(1)
                else:
                    self.ws_lost[index] = str(e)
                    return
                continue
            self.ws_frames[index] += 1
            if opcode == 0x1 and b'"state"' in payload[:40]:
                self.ws_states[index] += 1
                self.ws_states_since_connect[index] += 1


def _gaps_ms(stamps: list[int]) -> list[int]:
    return [b - a for a, b in zip(stamps, stamps[1:])]


def test_scenario_http_flood_during_a_charge(charging):
    """Spec "HTTP flood during a charge" (dual) and "Single-core layout on a chip with the errata" (single, the same
    bounds): 20 requests per second and 4 WebSocket sessions for 5 minutes of guest time during a charge."""
    if FLOOD_S < SPEC_FLOOD_S and not TRIAL:
        pytest.fail(f"NOVA_L2_FLOOD_S={FLOOD_S} is shorter than the scenario's {SPEC_FLOOD_S} s: "
                    "set NOVA_L2_TRIAL=1 for a trial of the code path")
    unit = charging
    port = unit["port"]
    layout = unit["layout"]
    layout_line = {"dual": "cores: Dual", "single": "cores: Single"}[layout]
    assert layout_line in _log(unit), f"the console never named the {layout_line} layout"

    relay_before = _relay_state(unit)
    interval_s = int(relay_before["hb_interval"])
    assert interval_s > 0, relay_before
    assert http_request(port, "POST", "/debug/stats-reset", headers=JSON_CT)[0] == 200
    relay_from = len(unit["relay_log"].read_text(errors="replace"))
    reads = StatsReads()
    first = reads.read(port)
    flood = Flood(port)
    host_from = time.monotonic()
    flood.start()
    samples = [first]
    # Bounded in host time by the esp-emu timeout and PACE_RANGE; the flood ends on the guest's clock.
    host_limit = host_from + FLOOD_S / PACE_RANGE[0] + 60
    try:
        while True:
            time.sleep(SAMPLE_EVERY_S)
            assert unit["emu"].poll() is None, "esp-emu exited during the flood"
            assert time.monotonic() < host_limit, f"the flood did not reach {FLOOD_S} guest seconds in time"
            samples.append(reads.read(port))
            if samples[-1]["uptime_ms"] - first["uptime_ms"] >= FLOOD_S * 1000:
                break
        host_s = flood.stop()
        last = reads.read(port)
    finally:
        flood.halt.set()
        flood.close()
        (unit["workdir"] / "flood-statuses.json").write_text(json.dumps(
            {"sent": flood.sent, "statuses": flood.statuses, "ws_ends": flood.ws_ends}, indent=1) + "\n")
    guest_s = (last["uptime_ms"] - first["uptime_ms"]) / 1000
    pace = guest_s / host_s

    relay_after = _relay_state(unit)
    relay_text = unit["relay_log"].read_text(errors="replace")[relay_from:]
    events = _relay_events(relay_text)
    cmd_stamps = [ms for kind, ms, _ in events if kind == "cmd"]
    pulse_stamps = [ms for kind, ms, body in events if kind == "cmd" and body == "SY"]
    bodies = [b for kind, _, b in events if kind == "cmd"]
    frame_gaps, pulse_gaps = _gaps_ms(cmd_stamps), _gaps_ms(pulse_stamps)

    figures = {
        "layout": layout,
        "guest_s": round(guest_s, 1), "host_s": round(host_s, 1), "pace_guest_per_host": round(pace, 2),
        "requests": {"sent": flood.sent, "answered_200": flood.answered, "statuses": flood.statuses,
                     "dropped_by_client": flood.dropped, "rate_per_host_s": round(flood.sent / host_s, 1),
                     "rate_per_guest_s": round(flood.sent / guest_s, 1),
                     "latency_ms_p50_max": [round(sorted(flood.latency_ms)[len(flood.latency_ms) // 2]),
                                            round(max(flood.latency_ms))] if flood.latency_ms else None},
        "ws": {"frames": flood.ws_frames, "states": flood.ws_states, "session_ends": flood.ws_ends,
               "states_since_last_connect": flood.ws_states_since_connect, "lost": flood.ws_lost},
        "stats_reads": {"samples": len(samples) + 1, "failed_tries": reads.failed_tries,
                        "longest_unanswered_s": round(reads.longest_unanswered_s, 1)},
        "trial": FLOOD_S < SPEC_FLOOD_S,
        "stats": {"slots_run_worst_us": last["control"]["slots_run_worst_us"],
                  "applier_run_worst_us": last["control"]["applier_run_worst_us"],
                  "snapshot_age_worst_ms": last["snapshot_age_worst_ms"],
                  "rapi_gap_worst_ms": last["rapi"]["gap_worst_ms"],
                  "rapi_round_trip_worst_ms": last["rapi"]["round_trip_worst_ms"],
                  "turns": last["control"]["turns"] - first["control"]["turns"],
                  "stuck_turns": last["control"]["stuck_turns"],
                  "zero_wait_caps": last["control"]["zero_wait_caps"],
                  "commands": last["commands"], "heap": last["heap"], "stack": last["stack"],
                  "flash_worst_op_us": last["flash"]["worst_op_us"]},
        "relay": {"hb_interval_s": interval_s, "pulses": len(pulse_stamps),
                  "pulse_gap_worst_ms": max(pulse_gaps, default=None),
                  "frame_gap_worst_ms": max(frame_gaps, default=None), "frames": len(cmd_stamps),
                  "hb_expired_before_after": [relay_before["hb_expired"], relay_after["hb_expired"]],
                  "hb_trigger_after": relay_after["hb_trigger"]},
        "kinds_seen": sorted(flood.kinds),
    }
    (unit["workdir"] / "figures.json").write_text(json.dumps(figures, indent=2) + "\n")
    (unit["workdir"] / "stats-samples.json").write_text(json.dumps(samples + [last]) + "\n")
    print(f"isolation figures ({layout}): {json.dumps(figures)}")

    # The flood was real.
    assert PACE_RANGE[0] <= pace <= PACE_RANGE[1], f"esp-emu ran {pace:.2f} guest s per host s; {figures}"
    assert flood.sent >= RATE_HZ * host_s * 0.9, f"the flood sent {flood.sent} requests in {host_s:.0f} s: {figures}"
    assert flood.answered >= ANSWERED_MIN * flood.sent, f"{flood.statuses}: {figures}"
    assert flood.ws_lost == [None] * WS_CLIENTS, f"a WebSocket session could not be reopened: {figures}"
    assert all(n > 0 for n in flood.ws_states_since_connect), f"a WebSocket session got no state: {figures}"
    # One restart would zero every worst-case figure unnoticed: the guest's clock only goes forward.
    uptimes = [x["uptime_ms"] for x in samples + [last]]
    assert all(a < b for a, b in zip(uptimes, uptimes[1:])), f"Nova restarted during the flood: {uptimes}"
    assert flood.dropped <= 0.1 * flood.sent, figures
    assert last["commands"]["woken"] + last["commands"]["at_deadline"] > 0, f"no command reached core 1: {figures}"

    # The bounds of task 7.3.
    stats = figures["stats"]
    assert 0 < stats["slots_run_worst_us"] < SLOTS_RUN_BOUND_US, figures
    assert stats["snapshot_age_worst_ms"] <= SNAPSHOT_AGE_BOUND_MS, figures
    assert 0 < stats["rapi_gap_worst_ms"] < REPLY_TIMEOUT_MS, figures
    assert stats["stuck_turns"] == 0 and stats["turns"] > 0, figures
    # The charge went on and no pulse was missed.
    assert flood.kinds == {"charging"}, figures
    assert pulse_stamps and max(pulse_gaps, default=0) < interval_s * 1000, figures
    assert relay_after["hb_expired"] == relay_before["hb_expired"], figures
    assert relay_after["hb_trigger"] == "0", figures
    assert "EVENT heartbeat expired" not in relay_text, "the relay saw the heartbeat expire"
    assert max(frame_gaps, default=0) < REPLY_TIMEOUT_MS, figures
    assert not {"FS", "FE"} & set(bodies), f"the charge was paused or resumed during the flood: {bodies}"
    assert not re.search(r"EVSE→ESP injected \$AB ", relay_text), "a controller reboot during the flood"
    assert _state(port)["status"]["kind"] == "charging"
    assert "FS" not in _relay_cmds_from(unit, relay_from)
