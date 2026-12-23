"""L2: a broker flood during a charge (change m2-mqtt-client task 6.8; spec `mqtt` "Flood during a charge" and "Message
on a measurement topic during a charge", design D6 and invariant I6, safety review 0.7 F5), run with the sixth topic
(`grid_power_limit`) and load shedding enabled (change m2-load-shedding task 5.8).

Chain: `test_reset.chain_unit` (simulator behind nova-rapi-relay `--augment`, esp-emu with the `test` image, a vehicle
charging at 16 A) with an MQTT record for a Mosquitto broker on the host (`mqtt_support.Broker`). Once the charge runs
and MQTT is connected, load shedding is enabled (9000 W, fallback `min`: the values flooded leave more than the charger's
maximum once two of them are 5 s apart, so it follows them without lowering the current):
1. a baseline of `BASELINE_S` with no traffic: the RAPI commands Nova sends on its own schedule (the relay's log);
2. 200 messages per second on the six topics (6 `mosquitto_pub -l` inside the broker's container, 33
   lines per second each) for `FLOOD_S` guest seconds (300, the spec's 5 minutes);
3. 60 guest seconds of unthrottled flood (`yes | mosquitto_pub -l` per topic inside the container: as fast as the
   broker can send, F5), and at its end, still flooding, mode Off.
The broker's container is capped at `BROKER_CPUS` and its publishers run at `nice 19`, so twelve busy publisher processes
cannot take the host cores esp-emu and the simulator need. Mosquitto still sends far faster than Nova drains its
1 KiB receive window, so the flood stays unthrottled as Nova sees it (`grid_power` reading the unthrottled value at
the Off shows it arrived). A guest kept busy all the time runs esp-emu at its raw speed: the guest pace of step 3 was
0.04 to 0.19 (2026-12-20), against about 1 for an idle or paced guest. Step 3 is therefore measured in guest seconds
with a pace floor of `UNTHROTTLED_PACE_FLOOR`, the HTTP timeouts are long, and every oracle is in guest time.

Oracles: the worst RAPI frame gap (`/debug/stats` `rapi.gap_worst_ms`, zeroed at the start of step 2) below 2000 ms;
the Off stored within 1000 ms of a guest time read before it was sent (`config: UserStored`, test_flash_churn.py's
method); `GET /api/v1/state` answered 200 by every probe, one per second through steps 2 and 3; the RAPI commands of
steps 2 and 3 before the Off are all of kinds the baseline sent (MQTT never acts on the charger) and the charge goes on;
shedding active on the flooded readings at the
end of step 2; no restart; MQTT still connected; the main stack's high-water mark at most 24,576 B (final safety review S1).

L2 only: esp-emu's network, cores and clock, a simulated controller, Mosquitto 2.1.4 in Docker. A manual local soak
(13 minutes at a step-3 pace of 0.19, up to about an hour at the floor; owner decision 2026-12-11: long floods never
run in CI or nightly): it runs only with `NOVA_L2_SOAK=1`, which no workflow and not `ci-run.sh` sets. `NOVA_L2_MQTT_FLOOD_S` shortens step 2 for a trial of
the code path and the test fails unless `NOVA_L2_TRIAL=1` says so. Switched on by NOVA_L2_HTTP, NOVA_L2_CONTROL and
NOVA_L2_MQTT, esp32s3 only. Logs and `figures.json` in `artifacts/mqtt-flood/`.
"""
import http.client
import json
import os
import shutil
import subprocess
import threading
import time
from pathlib import Path

import pytest

from console_support import emu_log, pytest_missing, stats, try_state, wait_kind
from mqtt_support import STACK_BOUND, TOPICS, Broker, main_stack_high_water, nvs_args, readings_of, status_of, wait_state
from shedding_support import LIMIT, LIMIT_W, put_shedding
from test_flash_churn import OFF_STORED_BOUND_MS, stored_after
from test_http import http_request, wait_until
from test_reset import BANNER, CHARGE_WAIT_S, chain_unit
from test_smoke_chain import _relay_events

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_SOAK") != "1", reason="NOVA_L2_SOAK not set (manual soak)"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

SPEC_FLOOD_S = 300
FLOOD_S = int(os.environ.get("NOVA_L2_MQTT_FLOOD_S", str(SPEC_FLOOD_S)))  # guest seconds
UNTHROTTLED_S = 60  # guest seconds
TRIAL = os.environ.get("NOVA_L2_TRIAL") == "1"
RATE_PER_S = 200
BASELINE_S = 120
RAPI_GAP_BOUND_MS = 2000
PACE_RANGE = (0.5, 2.0)
UNTHROTTLED_PACE_FLOOR = 0.02  # half the lowest pace measured with the guest saturated (0.04)
BROKER_CPUS = 1.5


FLOOD_TOPICS = [*TOPICS.values(), LIMIT]
SHEDDING = {"enabled": True, "power_limit_w": LIMIT_W, "current_limit_ma": None, "refresh_delay_s": 10,
            "fallback": "min", "rise_filter_s": 0}


def _base(topic: str) -> int:
    """The power limit stays above the house: a limit of 1 kW would pause the charge."""
    return LIMIT_W if topic == LIMIT else 1000


class _Paced:
    """`RATE_PER_S` messages per second over the six topics: one `mosquitto_pub -l` per topic, written on a clock."""

    def __init__(self, broker: Broker):
        self.procs = [subprocess.Popen(["docker", "exec", "-i", broker.name, "mosquitto_pub", "-t", t, "-l"],
                                       stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                      for t in FLOOD_TOPICS]
        self.sent = 0
        self.late_ticks = 0
        self.halt = threading.Event()
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self) -> None:
        period = len(self.procs) / RATE_PER_S
        due = time.monotonic()
        while not self.halt.is_set():
            for i, p in enumerate(self.procs):
                try:
                    p.stdin.write(f"{_base(FLOOD_TOPICS[i]) + (self.sent + i) % 997}\n".encode())
                    p.stdin.flush()
                except (BrokenPipeError, ValueError):
                    return
            self.sent += len(self.procs)
            due += period
            wait = due - time.monotonic()
            if wait > 0:
                time.sleep(wait)
            else:
                self.late_ticks += 1

    def alive(self) -> bool:
        return self.thread.is_alive() and all(p.poll() is None for p in self.procs)

    def stop(self) -> None:
        self.halt.set()
        self.thread.join(timeout=10)
        for p in self.procs:
            try:
                p.stdin.close()
            except OSError:
                pass
            p.terminate()
            try:
                p.wait(5)
            except subprocess.TimeoutExpired:
                p.kill()


class _Unthrottled:
    """`yes <n> | mosquitto_pub -l` per topic inside the broker's container: as fast as the broker takes them."""

    def __init__(self, broker: Broker):
        self.broker = broker
        self.procs = [subprocess.Popen(["docker", "exec", broker.name, "nice", "-n", "19", "sh", "-c",
                                       f"yes {_base(t) + 500 + i} | mosquitto_pub -t {t} -l"],
                                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                      for i, t in enumerate(FLOOD_TOPICS)]

    def alive(self) -> bool:
        return all(p.poll() is None for p in self.procs)

    def stop(self) -> None:
        # Killing `docker exec` leaves the pipeline running in the container: end `yes`, the publisher then reads EOF.
        subprocess.run(["docker", "exec", self.broker.name, "pkill", "-x", "yes"], capture_output=True, timeout=30)
        for p in self.procs:
            try:
                p.wait(15)
            except subprocess.TimeoutExpired:
                p.kill()


class _StateProbe:
    """`GET /api/v1/state` once per second on its own connection; every outcome and the slowest answer."""

    def __init__(self, port: int):
        self.port = port
        self.outcomes: dict[str, int] = {}
        self.slowest_s = 0.0
        self.halt = threading.Event()
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self) -> None:
        while not self.halt.wait(1.0):
            started = time.monotonic()
            try:
                status, _, _ = http_request(self.port, "GET", "/api/v1/state", timeout=60)
                outcome = str(status)
            except (OSError, http.client.HTTPException) as e:
                outcome = type(e).__name__
            self.slowest_s = max(self.slowest_s, time.monotonic() - started)
            self.outcomes[outcome] = self.outcomes.get(outcome, 0) + 1

    def stop(self) -> None:
        self.halt.set()
        self.thread.join(timeout=15)


def _kinds(relay: str, after_ms: int = -1, before_ms: int | None = None) -> dict[str, int]:
    """The RAPI commands Nova sent (`$XX ...` → `XX`) in the relay's log, between two relay times, with their counts."""
    out: dict[str, int] = {}
    for kind, ms, body in _relay_events(relay):
        if kind == "cmd" and ms >= after_ms and (before_ms is None or ms < before_ms):
            out[body[:2]] = out.get(body[:2], 0) + 1
    return out


def _relay_ms(relay: str) -> int:
    events = _relay_events(relay)
    return events[-1][1] if events else 0


def _run_for_guest_s(unit, seconds: int, alive, pace_floor: float = PACE_RANGE[0]) -> float:
    """Waits until `seconds` of guest time passed (checked every 5 s), the load still running; returns the host s."""
    host0, guest0 = time.monotonic(), stats(unit)["uptime_ms"]
    while True:
        time.sleep(5)
        assert unit["emu"].poll() is None, "esp-emu exited during the flood"
        assert alive(), "a publisher ended"
        assert time.monotonic() < host0 + seconds / pace_floor + 60, f"{seconds} guest seconds not reached in time"
        if stats(unit)["uptime_ms"] - guest0 >= seconds * 1000:
            return time.monotonic() - host0


def test_scenario_flood_during_a_charge():
    if FLOOD_S < SPEC_FLOOD_S and not TRIAL:
        pytest.fail(f"NOVA_L2_MQTT_FLOOD_S={FLOOD_S} is shorter than the task's {SPEC_FLOOD_S} s: "
                    "set NOVA_L2_TRIAL=1 for a trial of the code path")
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt-flood"
    image = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    with Broker(cpus=BROKER_CPUS) as broker:
        args, _ = nvs_args(broker)
        args += ["--mqtt-topic", f"grid_power_limit={LIMIT}"]
        with chain_unit(image, workdir, emu_timeout=f"{int(CHARGE_WAIT_S + BASELINE_S + FLOOD_S / PACE_RANGE[0] + UNTHROTTLED_S / UNTHROTTLED_PACE_FLOOR + 900)}s",
                        nvs_args=tuple(args)) as unit:
            port = unit["port"]
            wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
            wait_state(unit, "connected", 90)
            put_shedding(unit, SHEDDING)
            relay_log = unit["relay_log"]
            time.sleep(BASELINE_S)
            relay = relay_log.read_text(errors="replace")
            baseline = _kinds(relay)
            flood_from_ms = _relay_ms(relay)
            before = try_state(unit)
            assert http_request(port, "POST", "/debug/stats-reset", headers={"Content-Type": "application/json"})[0] == 200
            console_from = len(emu_log(unit))
            probe = _StateProbe(port)
            paced = _Paced(broker)
            try:
                paced_host_s = _run_for_guest_s(unit, FLOOD_S, paced.alive)
            finally:
                paced.stop()
            mid = try_state(unit)
            mqtt_mid = status_of(unit)
            unthrottled = _Unthrottled(broker)
            try:
                unthrottled_host_s = _run_for_guest_s(unit, UNTHROTTLED_S, unthrottled.alive, UNTHROTTLED_PACE_FLOOR)
                off_from_ms = _relay_ms(relay_log.read_text(errors="replace"))
                readings = readings_of(unit)
                flooded, flooded_limit = readings["grid_power"], readings.get("grid_power_limit")
                before_off = stats(unit)["uptime_ms"]
                status, _, doc = http_request(port, "POST", "/api/v1/commands/mode",
                                              headers={"Content-Type": "application/json"},
                                              body=json.dumps({"mode": "off"}).encode(), timeout=120)
                assert status == 200, (status, doc)
                wait_until(lambda: stored_after(emu_log(unit)[console_from:], before_off) is not None, timeout_s=300,
                           what="the Off stored, still flooding", step_s=1)
            finally:
                unthrottled.stop()
                probe.stop()
            last = stats(unit)
            mqtt_end = status_of(unit)
            console = emu_log(unit)[console_from:]
            relay = relay_log.read_text(errors="replace")
            # The broker's backlog keeps the guest busy, and slow, for a while after the publishers stop.
            top = main_stack_high_water(unit["emu_log"], after_ms=last["uptime_ms"], timeout_s=600)
    stored_at = stored_after(console, before_off)
    during = _kinds(relay, flood_from_ms, off_from_ms)
    figures = {
        "shedding_mid": mid and {"state": mid["shedding"]["state"], "cap": mid["limits"]["caps"]["load_shedding"]},
        "control_stack_used": last["stack"]["control_used"],
        "trial": FLOOD_S < SPEC_FLOOD_S, "flood_guest_s": FLOOD_S, "paced_host_s": round(paced_host_s, 1),
        "paced_sent": paced.sent, "paced_rate_per_host_s": round(paced.sent / paced_host_s, 1),
        "paced_late_ticks": paced.late_ticks, "unthrottled_host_s": round(unthrottled_host_s, 1),
        "unthrottled_pace": round(UNTHROTTLED_S / unthrottled_host_s, 3),
        "rapi_gap_worst_ms": last["rapi"]["gap_worst_ms"], "rapi_round_trip_worst_ms": last["rapi"]["round_trip_worst_ms"],
        "core0_lag_worst_us": last["flash"]["core0_lag_worst_us"], "stuck_turns": last["control"]["stuck_turns"],
        "off_stored_ms_after_the_request": stored_at - before_off if stored_at is not None else None,
        "state_probes": probe.outcomes, "state_probe_slowest_s": round(probe.slowest_s, 2),
        "rapi_baseline": baseline, "rapi_during_flood": during,
        "status_kind": [s and s["status"]["kind"] for s in (before, mid)],
        "grid_power_at_the_off": flooded, "grid_power_limit_at_the_off": flooded_limit,
        "mqtt_mid": {k: mqtt_mid[k] for k in ("state", "last_error", "dropped")},
        "mqtt_end": {k: mqtt_end[k] for k in ("state", "last_error", "dropped")},
        "heap_min_free": last["heap"]["min_free"], "main_stack_high_water": top,
    }
    workdir.mkdir(parents=True, exist_ok=True)
    workdir.joinpath("figures.json").write_text(json.dumps(figures, indent=2) + "\n")
    print(f"mqtt flood figures: {json.dumps(figures)}")

    assert BANNER not in console, "the firmware restarted"
    assert figures["rapi_gap_worst_ms"] < RAPI_GAP_BOUND_MS, figures
    assert stored_at is not None and stored_at - before_off <= OFF_STORED_BOUND_MS, figures
    assert set(probe.outcomes) == {"200"} and sum(probe.outcomes.values()) >= FLOOD_S // 2, figures
    assert during and set(during) <= set(baseline), f"RAPI commands outside the schedule during the flood: {figures}"
    assert flooded and flooded["value_milli"] == 1_500_000, f"the unthrottled flood did not reach Nova: {figures}"
    limit_milli = (_base(LIMIT) + 500 + FLOOD_TOPICS.index(LIMIT)) * 1000
    assert flooded_limit and flooded_limit["value_milli"] == limit_milli, f"the sixth topic did not: {figures}"
    assert figures["status_kind"] == ["charging", "charging"], figures
    assert figures["shedding_mid"]["state"] == "active", figures
    assert mqtt_mid["state"] == "connected" and mqtt_end["state"] == "connected", figures
    assert last["control"]["stuck_turns"] == 0, figures
    assert top <= STACK_BOUND, f"main stack high-water {top} B"
