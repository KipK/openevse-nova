"""L2: the state Nova publishes over MQTT and the order and pace of its session loop (change `m3-mqtt-discovery`, task
2.3; spec `mqtt`, design D5, D8, A23), on `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay
`--augment`, the OpenEVSE_Emulator simulator, a vehicle charging at 16 A) and a Mosquitto broker on the host. The unit
reaches the broker through `_Proxy`, a TCP forwarder of this module, so a session can be cut while the observer, which
subscribes at the broker itself, stays.

The test image gives two things the broker cannot (`POST /debug/mqtt`, `hooks.rs`): a log line for each publish's time
and for each measurement message as it is decoded, and a wait after each publish, which stands for a broker that
acknowledges late. The wait is inside Nova: esp-emu's user-mode network acknowledges Nova's bytes itself, so nothing on
the host can delay the TCP acknowledgement.

The age of a meter value is the host time at which its `decoded` line reached the log less the host time at which it
was published, so it holds the publisher's and the console's delays too: an upper bound.

L2 evidence only. Switched on by NOVA_L2_MQTT=1 (with HTTP, CONTROL and AUGMENT), esp32s3 only. Logs in
`artifacts/mqtt-state/`, figures in `artifacts/mqtt-state/figures.txt`.
"""
import contextlib
import json
import os
import re
import shutil
import socket
import statistics
import subprocess
import threading
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing, try_state, wait_kind
from mqtt_support import BASE, TOPICS, Broker, nvs_args, put, settings, wait_state
from shedding_support import put_shedding
from test_http import http_request, wait_until
from test_reset import CHARGE_WAIT_S, chain_unit
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

AVAILABILITY = f"{BASE}/availability"
# The topics of `api/mqtt.md` that exist with every option off, and those of the three options.
ALWAYS = ("status charge_enabled pause_reason resume_in_s vehicle_connected closed_gates fault_code link warnings current_ma power_w "
          "voltage_mv temperature_ddegc session_wh session_charge_time_s total_wh wifi_rssi_dbm mode current_limit_ma "
          "temporary_limit_ma temporary_limit_left_s permitted_ma limited_by installer_max_ma boost boost_left_s "
          "session_limit_kind session_limit_wh session_limit_used_wh session_limit_s session_limit_used_s "
          "session_limit_reached").split()
OPTIONAL = ("solar_state solar_reason solar_hold_left_s solar_current_ma solar_power_w battery_power_w shedding_state "
            "shedding_reason shedding_current_ma shedding_power_limit_w grid_power_w schedule_in_slot "
            "schedule_goal_reached schedule_goal_wh schedule_next_change_s schedule_slots").split()
MEASURED = ("charge_enabled", "current_ma", "power_w", "temperature_ddegc", "vehicle_connected", "pause_reason", "resume_in_s")
SESSION_BOUND_B = 6456 + 600  # D8: the session before this change, and the bound of the whole change
AGE_BOUND_S = 2.0
ONLINE_BOUND_S = 10.0


def _image() -> Path:
    return Path(os.environ.get("NOVA_L2_IMAGE", ""))


def _artifacts(name: str = "") -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt-state" / name


def _figures(name: str, figures: dict) -> None:
    line = f"2.3 {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    _artifacts().mkdir(parents=True, exist_ok=True)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


class _Proxy:
    """Forwards 127.0.0.1:`port` to the broker. `cut()` closes every connection and each new one until `restore()`."""

    def __init__(self, broker_port: int):
        self.broker_port = broker_port
        self.up = True
        self.socks: list[socket.socket] = []
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port = self.listener.getsockname()[1]
        threading.Thread(target=self._accept, daemon=True).start()

    def _accept(self) -> None:
        while True:
            try:
                unit, _ = self.listener.accept()
            except OSError:
                return
            if not self.up:
                unit.close()
                continue
            broker = socket.create_connection(("127.0.0.1", self.broker_port))
            self.socks += [unit, broker]
            for a, b in ((unit, broker), (broker, unit)):
                threading.Thread(target=self._pipe, args=(a, b), daemon=True).start()

    @staticmethod
    def _pipe(source: socket.socket, sink: socket.socket) -> None:
        with contextlib.suppress(OSError):
            while chunk := source.recv(4096):
                sink.sendall(chunk)
        for s in (source, sink):
            with contextlib.suppress(OSError):
                s.shutdown(socket.SHUT_RDWR)

    def cut(self) -> None:
        self.up = False
        while self.socks:
            with contextlib.suppress(OSError):
                self.socks.pop().shutdown(socket.SHUT_RDWR)

    def restore(self) -> None:
        self.up = True

    def close(self) -> None:
        self.cut()
        self.listener.close()


class _Tail:
    """Every console line from now on, with the host time at which it was there."""

    def __init__(self, path: Path):
        self.lines: list[tuple[float, str]] = []
        self.halt = threading.Event()
        self.file = path.open("rb")
        self.file.seek(0, os.SEEK_END)
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self) -> None:
        rest = b""
        while not self.halt.wait(0.02):
            *whole, rest = (rest + self.file.read()).split(b"\n")
            now = time.monotonic()
            self.lines += [(now, line.decode(errors="replace").rstrip("\r")) for line in whole]

    def find(self, pattern: str, since: int = 0) -> list[tuple[float, str]]:
        """`(host time, first group or the match)` of the lines from `since` that match."""
        rx = re.compile(pattern)
        return [(at, m.group(m.lastindex or 0)) for at, line in self.lines[since:] if (m := rx.search(line))]

    def close(self) -> None:
        self.halt.set()
        self.thread.join(timeout=5)
        self.file.close()


class _Meter:
    """A grid power value every 100 ms, the milliseconds since the start: each value tells when it was sent."""

    def __init__(self, broker: Broker):
        self.start = time.monotonic()
        self.sent: dict[int, float] = {}
        self.halt = threading.Event()
        self.proc = subprocess.Popen(["docker", "exec", "-i", broker.name, "mosquitto_pub", "-t",
                                      TOPICS["grid_power_topic"], "-l"], stdin=subprocess.PIPE,
                                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self) -> None:
        while not self.halt.wait(0.1):
            now = time.monotonic()
            value = int((now - self.start) * 1000)
            self.sent[value] = now
            self.proc.stdin.write(f"{value}\n".encode())
            self.proc.stdin.flush()

    def close(self) -> None:
        self.halt.set()
        self.thread.join(timeout=5)
        self.proc.stdin.close()
        self.proc.terminate()
        self.proc.wait(5)


@pytest.fixture(scope="module")
def chain():
    """A charging unit whose `nvs` holds an enabled MQTT record for the broker `home` behind the proxy, with an observer
    `sub` on `<base>/#` subscribed before the unit started."""
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    _artifacts().mkdir(parents=True, exist_ok=True)
    with Broker() as home, home.subscribe(f"{BASE}/#") as sub:
        proxy = _Proxy(home.port)
        args, _ = nvs_args(home)
        args[args.index("--mqtt-port") + 1] = str(proxy.port)
        try:
            with chain_unit(_image(), _artifacts("chain"), emu_timeout="3600s", nvs_args=tuple(args)) as unit:
                unit.update(broker=home, sub=sub, proxy=proxy, settings=settings(home, port=proxy.port))
                wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
                wait_state(unit, "connected", 90)
                sub.wait(AVAILABILITY, "online", timeout_s=30)
                yield unit
        finally:
            proxy.close()


def _debug(unit, ack_delay_ms: int = 0, trace: bool = False) -> None:
    status, _, doc = http_request(unit["port"], "POST", "/debug/mqtt", headers={"Content-Type": "application/json"},
                                  body=json.dumps({"ack_delay_ms": ack_delay_ms, "trace": int(trace)}).encode())
    assert status == 200, (status, doc)


def _command(unit, name: str) -> None:
    """One command, sent again while the minimum off time refuses it (409 `too_soon`)."""
    def accepted():
        status, doc = api(unit, "POST", f"/api/v1/commands/{name}", {}, session=True, timeout=30)
        assert status == 200 or doc["error"]["code"] == "too_soon", (name, status, doc)
        return status == 200

    wait_until(accepted, timeout_s=90, what=f"{name} accepted", step_s=2)


def _latest(sub, topic: str, payload: str, timeout_s: float = 30, mark: int = 0) -> None:
    """Wait until the last message of `<base>/<topic>` since `mark` is `payload`."""
    def ready():
        got = sub.since(mark, f"{BASE}/{topic}")
        return got and got[-1].payload == payload

    wait_until(ready, timeout_s=timeout_s, what=f"{topic} = {payload}", step_s=0.2)


def _new_session(unit, timeout_s: float = 60) -> list:
    """Stores the settings again, which ends the session with `offline` and starts another; returns the messages of the
    new one up to and with its `online`."""
    sub = unit["sub"]
    mark = sub.mark()
    put(unit, unit["settings"])
    sub.wait(AVAILABILITY, "offline", mark=mark, timeout_s=30)

    def done():
        got = sub.since(mark)
        start = next((i for i, m in enumerate(got) if (m.topic, m.payload) == (AVAILABILITY, "offline")), None)
        end = next((i for i, m in enumerate(got) if start is not None and i > start
                    and (m.topic, m.payload) == (AVAILABILITY, "online")), None)
        return end and got[start + 1:end + 1]

    return wait_until(done, timeout_s=timeout_s, what="the new session's `online`", step_s=0.2)


def _names(messages: list) -> list[str]:
    return [m.topic.removeprefix(f"{BASE}/") for m in messages if m.topic.startswith(f"{BASE}/")]


def test_scenario_charging(chain):
    """Spec "Charging" and "Options off": a new session publishes every topic that exists, `status` first, then `online`,
    and none of the options'; `pause_reason` and `closed_gates` read `none`, the values are those of the charge."""
    unit, sub = chain, chain["sub"]
    round_ = _new_session(unit)
    names = _names(round_)
    assert names[0] == "status" and names[-1] == "availability", names
    assert set(ALWAYS) <= set(names), sorted(set(ALWAYS) - set(names))
    assert not set(OPTIONAL) & set(names), sorted(set(OPTIONAL) & set(names))
    first = {m.topic.removeprefix(f"{BASE}/"): m.payload for m in reversed(round_)}
    assert first["status"] == "charging" and first["pause_reason"] == "none" and first["closed_gates"] == "none", first
    assert first["vehicle_connected"] == "ON" and first["link"] == "up" and int(first["current_ma"]) > 0, first
    assert unit["broker"].retained(f"{BASE}/status") == "charging"


def test_scenario_paused_by_the_user(chain):
    """Spec "Paused by the user": `status` reads `paused` and `pause_reason` `user_pause`."""
    unit, sub = chain, chain["sub"]
    mark = sub.mark()
    _command(unit, "pause")
    try:
        _latest(sub, "status", "paused", mark=mark)
        _latest(sub, "pause_reason", "user_pause", mark=mark)
    finally:
        _command(unit, "resume")
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the resume")
    _latest(sub, "status", "charging", mark=mark)
    _latest(sub, "pause_reason", "none", mark=mark)


def test_scenario_stale_snapshot(chain):
    """Spec "Stale snapshot" and "Value known again", with the RAPI link to the controller cut: `status` reads `unknown`
    and the measured topics `None`; once the link is back they are numbers again."""
    unit, sub = chain, chain["sub"]
    mark = sub.mark()
    assert _control(unit["relay_ctl"], "cut 20") == "ok"
    _latest(sub, "status", "unknown", mark=mark)
    for name in MEASURED:
        _latest(sub, name, "None", mark=mark)
    _latest(sub, "link", "down", mark=mark)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the cut")

    def numbers():
        got = {name: sub.since(mark, f"{BASE}/{name}")[-1].payload for name in ("current_ma", "power_w")}
        return all(v != "None" and int(v) > 0 for v in got.values())

    wait_until(numbers, timeout_s=60, what="the current and power known again", step_s=0.5)
    _latest(sub, "status", "charging", mark=mark)


def test_scenario_state_changed_during_a_cut(chain):
    """Spec "State changed during a cut": the charge is paused, the session is lost, the charge resumes and Nova connects
    again: `status` publishes `charging` before `availability` publishes `online`."""
    unit, sub, proxy = chain, chain["sub"], chain["proxy"]
    mark = sub.mark()
    _command(unit, "pause")
    _latest(sub, "status", "paused", mark=mark)
    mark = sub.mark()
    try:
        proxy.cut()
        sub.wait(AVAILABILITY, "offline", mark=mark, timeout_s=30)  # the will
        _command(unit, "resume")
        wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge during the cut")
        mark = sub.mark()
    finally:
        proxy.restore()
    sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=120)
    got = [(m.topic.removeprefix(f"{BASE}/"), m.payload) for m in sub.since(mark)]
    before = got[:got.index(("availability", "online"))]
    assert [p for name, p in before if name == "status"] == ["charging"], got


def test_scenario_online_at_the_latest_and_offline_before_it(chain):
    """Spec "Availability uses a retained last will": behind a broker that takes 500 ms to acknowledge each publish, the
    first round takes over 15 s, and `online` comes 10 s after the subscriptions all the same (one publish more at
    most). And a settings change that ends a session before its `online` leaves `offline`, after a normal DISCONNECT."""
    unit, sub, home = chain, chain["sub"], chain["broker"]
    tail = _Tail(unit["emu_log"])
    try:
        _debug(unit, ack_delay_ms=500)
        round_ = _new_session(unit)
        online_at = round_[-1].at
        connected_at = tail.find(r"mqtt: connected$")[-1][0]
        took = online_at - connected_at
        missing = sorted(set(ALWAYS) - set(_names(round_)))
        _figures("online with a slow broker", {"after_connected_host_s": round(took, 2), "values_out": len(round_) - 1,
                                               "values_not_out": len(missing)})
        assert missing, f"the round was complete before the deadline ({took:.1f} s)"
        assert ONLINE_BOUND_S - 1 <= took <= ONLINE_BOUND_S + 2, f"`online` {took:.1f} s after `connected`"

        # The same again, closed before `online`.
        lines = len(tail.lines)
        put(unit, unit["settings"])
        wait_until(lambda: tail.find(r"mqtt: connected$", lines), timeout_s=30, what="the new session", step_s=0.2)
        mark, logged = sub.mark(), len(home.log_lines("Client nova-l2"))
        put(unit, {**unit["settings"], "enabled": False})
        sub.wait(AVAILABILITY, "offline", mark=mark, timeout_s=10)
        assert home.retained(AVAILABILITY) == "offline"
        assert not [m for m in sub.since(mark, AVAILABILITY) if m.payload == "online"], "`online` after the change"
        wait_until(lambda: any(line.rstrip().endswith("disconnected.") for _, line in
                               home.log_lines("Client nova-l2")[logged:]), timeout_s=10, what="a normal DISCONNECT")
    finally:
        _debug(unit)
        tail.close()
        mark = sub.mark()
        put(unit, unit["settings"])
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=90)


@pytest.fixture
def all_options(chain):
    """Solar charging, load shedding and the schedule on: every topic of the table exists."""
    unit = chain
    solar = {"enabled": True, "reference": "grid", "accepted_grid_power_w": 0, "hold_s": 60, "battery": "none",
             "refresh_delay_s": 30}
    shedding = {"enabled": True, "power_limit_w": 500_000, "current_limit_ma": None, "refresh_delay_s": 30,
                "fallback": "min", "rise_filter_s": 0}
    schedule = {"enabled": True, "sun_outside": False, "goal_wh": None, "random_start_min": 0,
                "time_zone": {"name": "UTC", "offset_min": 0, "summer": None},
                "slots": [{"days": 127, "start_minute": 1320, "end_minute": 360}]}

    def store(path: str, body: dict) -> None:
        wait_until(lambda: api(unit, "PUT", path, body, session=True, timeout=30)[0] == 200, timeout_s=120,
                   what=f"PUT {path}", step_s=2)

    store("/api/v1/installer/solar", solar)
    put_shedding(unit, shedding)
    store("/api/v1/schedule", schedule)
    try:
        yield unit
    finally:
        store("/api/v1/schedule", {**schedule, "enabled": False})
        put_shedding(unit, {**shedding, "enabled": False})
        store("/api/v1/installer/solar", {**solar, "enabled": False})


@pytest.mark.parametrize("ack_delay_ms", [0, 500])
def test_scenario_meter_values_stay_fresh_while_all_values_go_out(all_options, ack_delay_ms):
    """Design D5 (safety review M2): a meter value every 100 ms, a new session in which all 47 values go out, with a
    broker that acknowledges at once and one that takes 500 ms: no value is older than 2 s when decoded, and each one
    sent is decoded. The time of one publish (A23) and the session's heap (D8) are the figures."""
    unit = all_options
    tail = _Tail(unit["emu_log"])
    meter = None
    try:
        _debug(unit, ack_delay_ms=ack_delay_ms, trace=True)
        meter = _Meter(unit["broker"])
        time.sleep(3)  # the old session is reading
        sub, lines = unit["sub"], len(tail.lines)
        started = time.monotonic()
        round_ = _new_session(unit)
        first = sub.since(0).index(round_[0])

        wait_until(lambda: set(ALWAYS + OPTIONAL) <= set(_names(sub.since(first))), timeout_s=60,
                   what="every topic once", step_s=0.5)
        everything_out = time.monotonic()
        time.sleep(3)
        meter.halt.set()
        time.sleep(3)

        # The lines of the new session only.
        since = max(i for i in range(lines, len(tail.lines)) if tail.lines[i][1].endswith("mqtt: connecting"))
        decoded = [(at, int(v)) for at, v in tail.find(r"mqtt: decoded (\d+)$", since)]
        times_us = [int(v) for _, v in tail.find(r"mqtt: published in (\d+) us$", since)]
        holds = [int(v) for _, v in tail.find(r"mqtt: session holds (\d+) B$", since)]
        assert not tail.find(r"mqtt: \S+ skipped", since), "a message did not fit"
        assert decoded and times_us, (len(decoded), len(times_us))

        values = [v for _, v in decoded]
        sent = sorted(v for v in meter.sent if values[0] <= v <= values[-1])
        ages = [at - meter.sent[v] for at, v in decoded]
        figures = {"ack_delay_ms": ack_delay_ms, "decoded": len(decoded), "lost": len(set(sent) - set(values)),
                   "age_max_s": round(max(ages), 3), "age_median_s": round(statistics.median(ages), 3),
                   "publishes": len(times_us), "publish_us_median": int(statistics.median(times_us)),
                   "publish_us_p90": sorted(times_us)[len(times_us) * 9 // 10], "publish_us_max": max(times_us),
                   "every_topic_after_s": round(everything_out - started, 1), "session_bytes": holds}
        _figures(f"meter values, ack delay {ack_delay_ms} ms", figures)
        assert sent == values, f"values sent and not decoded, or out of order: {figures}"
        # Measurements arrived from the subscriptions until after the last topic went out.
        assert decoded[0][0] <= round_[0].at + 1 and decoded[-1][0] >= everything_out, figures
        assert max(ages) <= AGE_BOUND_S, figures
        assert holds and max(holds) <= SESSION_BOUND_B, figures
    finally:
        _debug(unit)
        if meter:
            meter.close()
        tail.close()
