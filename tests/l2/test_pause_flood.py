"""L2: a pause and resume flood during a charge (change m1-firmware-integration task 8.3, m1-api-v1 task 8.4; spec
`charge-control` "Minimum off time"; m1-api-v1 D4 `too_soon`).

Chain: `test_reset.chain_unit` (simulator behind nova-rapi-relay `--augment`, esp-emu with the `test` image, a
commissioned, claimed, mode Normal unit with a vehicle charging at 16 A). Once the charge runs, a client alternates
`POST /api/v1/commands/pause` and `POST /api/v1/commands/resume` at 10 requests per second (one thread per request,
started on a 10 Hz clock whatever the answers' pace) for 300 s of the guest's own clock.

Oracles:
- the relay's frame log: the `$FE` frames Nova wrote and the simulator received number at most 10 (the 30 s minimum
  off time of charge-control D11 lets one resume through per 30 s) and at least one (the flood did reach resumes),
  and so do `$FS` frames (the pauses reached the controller);
- the 30 s rule, from both ends: Nova's console (guest clock, the clock the minimum off time counts on) gives at least
  30000 ms between every `$FE` and the `$FS` before it, and the relay's log (host clock, scaled by the pace the
  guest ran at) gives the same for the frames the simulator saw: the simulator never saw a resume within 30 s of a
  sleep;
- the API: no answer other than 200, 409 (`too_soon`, `mode_off`...) or 503 `busy`, at least one `too_soon` (the guard
  refused resumes), at least 95 % of the requests answered (a connection reset now and then is the server's connection
  budget, counted in the figures);
- the unit: no restart, no stuck control turn, the link still up at the end.

L2 only: the emulated chip and network and a simulated controller whose sleep is the relay's and the simulator's
model. A manual local soak, excluded from every CI job (owner decision 2026-12-11): it runs only with
`NOVA_L2_SOAK=1`, which no workflow and not `ci-run.sh` sets. `NOVA_L2_PAUSE_FLOOD_S` shortens the flood for a trial
of the code path and the test fails unless `NOVA_L2_TRIAL=1` says so (a shortened run is never the scenario).
Switched on by NOVA_L2_HTTP=1 and NOVA_L2_CONTROL=1, esp32s3 only. Logs and `figures.json` in
`artifacts/pause-flood/`.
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
from test_http import http_request, wait_until
from test_reset import BANNER, CHARGE_WAIT_S, _log, _state, chain_unit
from test_smoke_chain import _relay_events

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_SOAK") != "1", reason="NOVA_L2_SOAK not set (manual 5 min soak)"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

SPEC_FLOOD_S = 300  # the task's 5 minutes
FLOOD_S = int(os.environ.get("NOVA_L2_PAUSE_FLOOD_S", str(SPEC_FLOOD_S)))  # guest seconds
TRIAL = os.environ.get("NOVA_L2_TRIAL") == "1"
RATE_HZ = 10
MAX_IN_FLIGHT = 30
MIN_OFF_MS = 30_000  # charge-control D11
FE_MAX = SPEC_FLOOD_S * 1000 // MIN_OFF_MS  # one resume per window
PACE_RANGE = (0.25, 4.0)
_TX_RUN = re.compile(r"^\s*(\d+) INFO +rapi: \d+ TX \$(FS|FE) :", re.M)


class PauseFlood:
    """One request every 1 / RATE_HZ s, alternating pause and resume, each on its own connection and thread."""

    def __init__(self, port: int):
        self.port = port
        self.halt = threading.Event()
        self.lock = threading.Lock()
        self.sent = {"pause": 0, "resume": 0}
        self.dropped = 0
        self.in_flight = 0
        self.statuses: dict[str, int] = {}
        self.thread = threading.Thread(target=self._dispatcher, daemon=True)

    def start(self) -> None:
        self.started = time.monotonic()
        self.thread.start()

    def stop(self) -> float:
        self.halt.set()
        self.thread.join(timeout=30)
        return time.monotonic() - self.started

    def _dispatcher(self) -> None:
        due, n = time.monotonic(), 0
        while not self.halt.is_set():
            time.sleep(max(0.0, due - time.monotonic()))
            due += 1 / RATE_HZ
            kind = "pause" if n % 2 == 0 else "resume"
            n += 1
            with self.lock:
                if self.in_flight >= MAX_IN_FLIGHT:
                    self.dropped += 1
                    continue
                self.in_flight += 1
                self.sent[kind] += 1
            threading.Thread(target=self._request, args=(kind,), daemon=True).start()

    def _request(self, kind: str) -> None:
        try:
            status, _, doc = http_request(self.port, "POST", f"/api/v1/commands/{kind}", headers=JSON_CT, body=b"{}",
                                          timeout=20)
            outcome = f"{status}:{doc['error']['code']}" if status != 200 and doc else str(status)
        except (OSError, ValueError, KeyError, http.client.HTTPException) as e:
            outcome = type(e).__name__
        with self.lock:
            self.statuses[f"{kind}:{outcome}"] = self.statuses.get(f"{kind}:{outcome}", 0) + 1
            self.in_flight -= 1


def _stats(port: int) -> dict:
    deadline = time.monotonic() + 30
    while True:
        try:
            status, _, doc = http_request(port, "GET", "/debug/stats", timeout=20)
            if status == 200:
                return doc
        except (OSError, http.client.HTTPException):
            pass
        assert time.monotonic() < deadline, "/debug/stats unanswered for 30 s"
        time.sleep(1)


def test_scenario_pause_resume_flood_during_a_charge():
    if FLOOD_S < SPEC_FLOOD_S and not TRIAL:
        pytest.fail(f"NOVA_L2_PAUSE_FLOOD_S={FLOOD_S} is shorter than the task's {SPEC_FLOOD_S} s: "
                    "set NOVA_L2_TRIAL=1 for a trial of the code path")
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "pause-flood"
    image = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    with chain_unit(image, workdir, emu_timeout=f"{int(CHARGE_WAIT_S + 4 * FLOOD_S + 300)}s") as unit:
        port = unit["port"]
        wait_until(lambda: _state(port)["status"]["kind"] == "charging", timeout_s=CHARGE_WAIT_S,
                   what="the charge to start", step_s=2)
        console_from = len(_log(unit))
        relay_from = len(unit["relay_log"].read_text(errors="replace"))
        first = _stats(port)
        flood = PauseFlood(port)
        host_from = time.monotonic()
        flood.start()
        try:
            while True:
                time.sleep(15)
                assert unit["emu"].poll() is None, "esp-emu exited during the flood"
                assert time.monotonic() < host_from + FLOOD_S / PACE_RANGE[0] + 60, \
                    f"the flood did not reach {FLOOD_S} guest seconds in time"
                if _stats(port)["uptime_ms"] - first["uptime_ms"] >= FLOOD_S * 1000:
                    break
        finally:
            host_s = flood.stop()
        last = _stats(port)
        console = _log(unit)[console_from:]
        relay_text = unit["relay_log"].read_text(errors="replace")[relay_from:]
        final = _state(port)

    guest_s = (last["uptime_ms"] - first["uptime_ms"]) / 1000
    pace = guest_s / host_s
    events = _relay_events(relay_text)
    relay_run = [(ms, body) for kind, ms, body in events if kind == "cmd" and body in ("FS", "FE")]
    console_run = [(int(m.group(1)), m.group(2)) for m in _TX_RUN.finditer(console)]
    fe_relay = [ms for ms, b in relay_run if b == "FE"]
    fs_relay = [ms for ms, b in relay_run if b == "FS"]

    def gaps(frames: list[tuple[int, str]]) -> list[int]:
        """Time from the last `$FS` before each `$FE` to that `$FE`."""
        out, last_fs = [], None
        for ms, body in frames:
            if body == "FS":
                last_fs = ms
            elif last_fs is not None:
                out.append(ms - last_fs)
        return out

    guest_gaps, relay_gaps = gaps(console_run), gaps(relay_run)
    statuses = flood.statuses
    answered = sum(v for k, v in statuses.items() if k.split(":")[1] in ("200", "409", "503"))
    figures = {
        "guest_s": round(guest_s, 1), "host_s": round(host_s, 1), "pace_guest_per_host": round(pace, 2),
        "trial": FLOOD_S < SPEC_FLOOD_S, "sent": flood.sent, "dropped_by_client": flood.dropped,
        "statuses": statuses, "relay_fe": len(fe_relay), "relay_fs": len(fs_relay),
        "console_fe": sum(1 for _, b in console_run if b == "FE"), "console_fs": sum(1 for _, b in console_run if b == "FS"),
        "fe_after_fs_guest_ms": guest_gaps, "fe_after_fs_relay_ms": relay_gaps,
        "stuck_turns": last["control"]["stuck_turns"], "final_state": final["status"]["kind"], "link": final["link"],
    }
    workdir.joinpath("figures.json").write_text(json.dumps(figures, indent=2) + "\n")
    print(f"pause flood figures: {json.dumps(figures)}")

    assert PACE_RANGE[0] <= pace <= PACE_RANGE[1], f"esp-emu ran at {pace:.2f} guest s per host s: {figures}"
    assert BANNER not in console, "the firmware restarted"
    assert len(fs_relay) >= 1 and len(fe_relay) >= 1, f"the flood reached no pause or no resume: {figures}"
    assert len(fe_relay) <= FE_MAX, f"{len(fe_relay)} `$FE` in {FLOOD_S} guest seconds: {figures}"
    assert guest_gaps and all(g >= MIN_OFF_MS for g in guest_gaps), f"a resume within 30 s of a pause (guest): {guest_gaps}"
    # The simulator's side: relay timestamps are host time, the minimum off time is the guest's.
    assert all(g >= MIN_OFF_MS / 1000 * 1000 / max(pace, 1.0) * 0.95 for g in relay_gaps) and relay_gaps, \
        f"the simulator saw a resume within 30 s of a sleep: {relay_gaps} (pace {pace:.2f})"
    assert any(k.endswith(":409:too_soon") for k in statuses), f"the guard never refused a resume: {statuses}"
    assert set(k.split(":")[1] for k in statuses if k.split(":")[1].isdigit()) <= {"200", "409", "503"}, statuses
    # Ten new connections per second against seven HTTP tasks: a few resets are the server's connection budget at
    # work (recorded in the figures), a pause the guard never saw would be the failure, so the bound is loose.
    assert answered >= 0.95 * sum(flood.sent.values()), figures
    assert last["control"]["stuck_turns"] == 0, figures
    assert final["link"] == "up", final
