"""Helpers of the load shedding L2 tests (change m2-load-shedding, group 5, task 5.1): a publisher of chosen values,
live or retained, on demand; a house plant that publishes grid power = house + voltage x phases x the vehicle's current;
and the reads of the state and of the relay's frame log that the oracles use.

The plant takes the vehicle's current from the simulator (`/api/evse/status` `actual_current`): the value its `$GG`
reports, so what the unit measures.

L2 only: esp-emu's clock and network, a simulated controller and vehicle, Mosquitto in Docker.
"""
import json
import subprocess
import threading
import time
import urllib.request
from collections import deque

from console_support import RelayClock, api, exchanges, relay_text, stats, try_state
from mqtt_support import TOPICS, Broker

POWER = TOPICS["grid_power_topic"]
L1, L2, L3, VOLT = (TOPICS[k] for k in ("grid_current_l1_topic", "grid_current_l2_topic", "grid_current_l3_topic",
                                        "grid_voltage_topic"))
LIMIT = "nova/meter/power_limit"
SIGNAL = "nova/meter/overrun"  # the "limit exceeded" signal (m5-overrun-signal)
METER = "nova/meter/#"
SHEDDING = "/api/v1/installer/shedding"
# The nominal voltage of the fixture unit: what Nova uses while no voltage is published, so the plant's true one.
VOLTS = 230
LIMIT_W = 9000
# Guest seconds per host second outside which a host-clock reading of a device duration proves nothing (test_mqtt.py).
PACE_RANGE = (0.8, 1.25)


class Pub:
    """A chosen value on a chosen topic, live or retained, on demand: one `mosquitto_pub -l` per (topic, retain) inside
    the broker's container, started on first use and again after a broker restart ended it. A send costs one line on a
    pipe, so the time it leaves is the time of the call."""

    def __init__(self, broker: Broker):
        self.broker = broker
        self._procs: dict[tuple[str, bool], subprocess.Popen] = {}
        self._lock = threading.Lock()

    def send(self, topic: str, payload, retain: bool = False) -> None:
        with self._lock:
            p = self._procs.get((topic, retain))
            if p is None or p.poll() is not None:
                p = subprocess.Popen(
                    ["docker", "exec", "-i", self.broker.name, "mosquitto_pub", *self.broker._auth(), "-t", topic, "-l",
                     *(["-r"] if retain else [])],
                    stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                self._procs[topic, retain] = p
            try:
                p.stdin.write(f"{payload}\n".encode())
                p.stdin.flush()
            except (BrokenPipeError, ValueError):
                del self._procs[topic, retain]

    def clear_retained(self, *topics: str) -> None:
        for topic in topics:
            subprocess.run(["docker", "exec", self.broker.name, "mosquitto_pub", *self.broker._auth(), "-t", topic,
                            "-r", "-n"], check=True, capture_output=True, timeout=30)

    def close(self) -> None:
        with self._lock:
            for p in self._procs.values():
                p.terminate()
            for p in self._procs.values():
                try:
                    p.wait(5)
                except subprocess.TimeoutExpired:
                    p.kill()
            self._procs.clear()


def sim_get(unit, path: str) -> dict:
    with urllib.request.urlopen(f"http://127.0.0.1:{unit['sim_http']}{path}", timeout=10) as r:
        return json.loads(r.read())


def sim_post(unit, path: str, body: dict | None = None) -> None:
    request = urllib.request.Request(
        f"http://127.0.0.1:{unit['sim_http']}{path}", method="POST",
        data=b"" if body is None else json.dumps(body).encode(), headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=10) as r:
        r.read()


class Plant:
    """A house behind one meter: every `period_s`, while `running`, grid power = `house_w` + 230 V x the vehicle's
    current of `delay_s` ago, published on `topic` (`retain` as the broker stores it). `also(amps)` gives the other
    readings of the same report as (topic, payload) pairs. `error` holds what stopped the thread."""

    def __init__(self, unit, pub: Pub, phases: int = 1):
        self.unit, self.pub, self.phases = unit, pub, phases
        self.house_w, self.delay_s, self.period_s = 0, 0.0, 2.0
        self.topic, self.retain, self.also = POWER, False, None
        self.running = False
        self.error: BaseException | None = None
        self._history: deque[tuple[float, float]] = deque(maxlen=64)
        self._lock = threading.Lock()
        self._halt = threading.Event()
        self._thread = threading.Thread(target=self._run, daemon=True)
        self._thread.start()

    def tick(self) -> int:
        """One report now; returns the grid power published, W."""
        with self._lock:
            return self._report()

    def _report(self) -> int:
        now = time.monotonic()
        amps = sim_get(self.unit, "/api/evse/status")["actual_current"]
        self._history.append((now, amps))
        seen = next((a for at, a in reversed(self._history) if at <= now - self.delay_s), self._history[0][1])
        watts = round(self.house_w + VOLTS * self.phases * seen)
        self.pub.send(self.topic, watts, self.retain)
        for topic, payload in (self.also(seen) if self.also else ()):
            self.pub.send(topic, payload, self.retain)
        return watts

    def _run(self) -> None:
        due = time.monotonic()
        while not self._halt.wait(max(0.0, due - time.monotonic())):
            with self._lock:
                if self.running:
                    try:
                        self._report()
                    except Exception as e:  # reported by the test that waits on the plant
                        self.error = e
                        return
            due = max(due + self.period_s, time.monotonic())

    def stop(self) -> None:
        """No report after this returns."""
        with self._lock:
            self.running = False

    def close(self) -> None:
        self._halt.set()
        self._thread.join(timeout=10)


# --- the unit ------------------------------------------------------------------------------------------------------

def cap_of(state: dict):
    return state["limits"]["caps"]["load_shedding"]


def brief(state: dict) -> dict:
    """What a failed wait shows."""
    return {"status": state["status"], "cap": cap_of(state), "binding": state["limits"]["binding"],
            "permitted": state["limits"]["permitted_ma"], "gates": state["closed_gates"],
            "resume_in_ms": state.get("resume_in_ms"), "shedding": state["shedding"]}


def wait_for(unit, pred, what: str, timeout_s: float = 30, step_s: float = 0.2) -> tuple[float, dict]:
    """The first state document that satisfies `pred`, with the host time at which it was asked for."""
    deadline = time.monotonic() + timeout_s
    last = None
    while True:
        plant = unit.get("plant")
        assert plant is None or plant.error is None, f"the plant stopped: {plant.error!r}"
        at = time.monotonic()
        s = try_state(unit)
        if s:
            last = s
            if pred(s):
                return at, s
        assert at < deadline, f"{what} not seen in {timeout_s} s; last: {last and brief(last)}"
        time.sleep(step_s)


def wait_uptime(unit, uptime_ms: float, step_s: float = 0.1) -> None:
    """Waits for the unit's clock: a device duration on a slow guest takes longer on the host."""
    deadline = time.monotonic() + 120
    while stats(unit)["uptime_ms"] < uptime_ms:
        assert time.monotonic() < deadline, f"the guest did not reach {uptime_ms:.0f} ms of uptime"
        time.sleep(step_s)


def samples(unit, guest_s: float, step_s: float = 0.5) -> list[dict]:
    """The state documents of the next `guest_s` seconds of the unit's clock (a window to watch, not a wait)."""
    end_ms, deadline = stats(unit)["uptime_ms"] + guest_s * 1000, time.monotonic() + 120
    out = []
    while stats(unit)["uptime_ms"] < end_ms:
        assert time.monotonic() < deadline, f"the guest did not live {guest_s} s"
        if s := try_state(unit):
            out.append(s)
        time.sleep(step_s)
    assert out, "no state answered in the window"
    return out


def put_shedding(unit, doc: dict, timeout_s: float = 120) -> dict:
    """`PUT installer/shedding`, retried while the image is not yet marked valid (409 `image_not_confirmed`, about 31 s
    after a start)."""
    deadline = time.monotonic() + timeout_s
    while True:
        status, answer = api(unit, "PUT", SHEDDING, doc, session=True, timeout=30)
        if status == 409 and answer["error"]["code"] == "image_not_confirmed" and time.monotonic() < deadline:
            time.sleep(2)
            continue
        assert status == 200, (status, answer)
        assert answer == doc, answer
        return answer


class Relay:
    """Nova's commands on the wire, with the relay's milliseconds mapped to the host clock."""

    def __init__(self, unit):
        self.unit = unit
        self.clock = RelayClock(unit)

    def ms(self, host_time: float) -> float:
        return self.clock.relay_ms(host_time)

    def commands(self, after_ms: float = 0, before_ms: float = float("inf")) -> list[tuple[int, str]]:
        return [(e["ms"], e["body"]) for e in exchanges(relay_text(self.unit)) if after_ms <= e["ms"] <= before_ms]

    def run_frames(self, after_ms: float = 0) -> list[tuple[int, str]]:
        """`$FS`, `$FE` and `$SB`."""
        return [(ms, b) for ms, b in self.commands(after_ms) if b in ("FS", "FE", "SB")]

    def wait(self, body: str, after_ms: float, timeout_s: float = 30) -> int:
        """The relay time of the first `body` command after `after_ms`."""
        deadline = time.monotonic() + timeout_s
        while True:
            got = self.commands(after_ms)
            for ms, b in got:
                if b == body:
                    return ms
            assert time.monotonic() < deadline, \
                f"no `${body}` within {timeout_s} s; commands: {[b for _, b in got if not b.startswith(('G', 'SY'))]}"
            time.sleep(0.1)


class Pace:
    """Guest seconds per host second since its creation, from the guest's `uptime_ms`: the bounds of the spec are device
    time, the relay and the broker stamp host time."""

    def __init__(self, unit):
        self.unit = unit
        self.host, self.guest_ms = time.monotonic(), stats(unit)["uptime_ms"]

    def ratio(self) -> float:
        host, guest_ms = time.monotonic() - self.host, stats(self.unit)["uptime_ms"] - self.guest_ms
        ratio = guest_ms / 1000 / host
        assert PACE_RANGE[0] <= ratio <= PACE_RANGE[1], \
            f"esp-emu ran at {ratio:.2f} guest s per host s over {host:.0f} s: the timing bounds do not apply"
        return ratio
