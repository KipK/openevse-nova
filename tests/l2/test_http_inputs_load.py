"""L2: senders that report every second or faster (change `m3-http-inputs`, task 4.5; spec `http-inputs` "Sustained feed",
"Fast senders" and "Volatile ingestion", design I6 and the connections of D1), on `test_reset.chain_unit` (esp-emu with the
`test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator) with a Mosquitto broker on the host.

1. `test_scenario_report_each_second_on_an_idle_unit`: no vehicle, one client that keeps its connections, one report per
   second for 60 s: every 200 read although Nova closes after each, no flash operation, the `nvs` bytes unchanged. That a
   restart empties the readings is in `test_http_inputs.py`.
2. `test_scenario_fast_senders_and_a_pause`: four event streams, two such clients every 500 ms, a pause.
3. `test_scenario_load_and_an_off`: a charge with the same streams, two idle clients that take a connection each, a sender
   per second, accepted and refused reports back to back, a value per second on four MQTT topics and user commands, for
   60 s; then mode Off under that load. Only one of the seven connections is free: a refused one is tried again, as a
   real client does, and the time to an answer counts the tries.

4. `test_scenario_reports_during_an_update` (task 6.2): the same sender for both groups across a real upload beside two
   streams and the restart into the new image, which finds the token and the sources and no reading.

Oracles: the pilot (`$SC`, `$FS` at the relay), the stores of the console, the worst RAPI gap, the pulses at the relay,
the lowest free heap. Figures in `artifacts/http-inputs-load/figures.txt`.

`NOVA_L2_SOAK=1` (manual, never in CI) makes the reports of 1 and the load of 3 last 600 s instead of 60. L2 evidence
only: the sockets the host sees are esp-emu's forwarder, not a network. Switched on by NOVA_L2_MQTT=1 (with HTTP,
CONTROL and AUGMENT), esp32s3 only.
"""
import http.client
import itertools
import json
import os
import select
import shutil
import socket
import threading
import time
from pathlib import Path

import pytest

import test_solar
from console_support import JSON, api, emu_log, pytest_missing, sim, stats, stats_reset, wait_kind
from http_input_support import CAR, METER, OK, TOKEN, VEHICLE, code, issue, report, sources, token_status
from mqtt_support import (MEASUREMENTS, MQTT, STACK_BOUND, TOPICS, Broker, Feeder, get, main_stack_high_water, nvs_args,
                          put_resource, readings_of, wait_state)
from nvs_support import TEST_PIN
from ota_chain import (ChainEmu, DIST, banners, login_token, optional_image, park_vehicle, pulses, relay_state, run_upload,
                       sim_state, tx_stamps, wait_confirmed_boot, wait_lock_released, worst_gap)
from shedding_support import SHEDDING, Relay, put_shedding, wait_uptime
from test_flash_churn import DROPPED, OFF_STORED_BOUND_MS, stored_after, stores
from test_http import STATION, http_request, wait_until
from test_mqtt_off_store import _Stream
from test_reset import BANNER, CHARGE_WAIT_S, chain_unit
from test_shedding import ASLEEP, _input, _shedding
from test_vehicle_http import NO_TOPIC
from ws_client import HandshakeRefused

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

FEED_S = 600 if os.environ.get("NOVA_L2_SOAK") == "1" else 60
STREAMS = 4
HEAP_FLOOR = 32 * 1024  # `HEAP_FLOOR_BYTES` of http.rs
MODE, PAUSE, RESUME = "/api/v1/commands/mode", "/api/v1/commands/pause", "/api/v1/commands/resume"
PERMANENT = "/api/v1/commands/permanent-limit"
UPLOAD_RATE = "30k"
OVER_HTTP = ("grid_power", "battery_power")
OVER_MQTT = {k: v for k, v in TOPICS.items() if k != "grid_power_topic"}


def _artifacts() -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "http-inputs-load"


def _figures(name: str, figures: dict) -> None:
    line = f"4.5 {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


@pytest.fixture(scope="module")
def unit():
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    shutil.rmtree(_artifacts(), ignore_errors=True)
    _artifacts().mkdir(parents=True)
    with Broker() as broker:
        args, secrets = nvs_args(broker)
        with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts() / "chain", emu_timeout="7200s",
                        nvs_args=tuple(args), secrets=secrets or None) as unit:
            issue(unit)
            sources(unit, OVER_HTTP, **OVER_MQTT)
            wait_state(unit, "connected", 90)
            unit.update(broker=broker, relay=Relay(unit))
            yield unit


class _Clock(threading.Thread):
    """Calls `step()` every `period_s` until `stop()`, which gives back what an exception of it was."""

    def __init__(self, period_s: float, step):
        super().__init__(daemon=True)
        self.period_s, self.step = period_s, step
        self.halt, self.error = threading.Event(), None
        self.start()

    def run(self) -> None:
        due = time.monotonic()
        while not self.halt.wait(max(0.0, due - time.monotonic())):
            try:
                self.step()
            except Exception as e:  # noqa: BLE001 - raised by `stop()`
                self.error = e
                return
            due = max(due + self.period_s, time.monotonic())

    def stop(self) -> None:
        self.halt.set()
        self.join(timeout=30)
        if self.error:
            raise self.error


class _KeepAlive:
    """A sender that asks for keep-alive and would send every report on one connection, as a pool of a real client does: it
    opens another only once an answer said `Connection: close`. A connection that fails is never hidden: `failed` holds
    each one, and the report is sent again. That Nova does close is in `test_api_routes.py`."""

    def __init__(self, unit):
        self.unit = unit
        self.conn = http.client.HTTPConnection("127.0.0.1", unit["port"], timeout=10)
        self.sent = self.accepted = self.told_to_close = 0
        self.failed: list[str] = []
        self.ms: list[float] = []

    def step(self) -> None:
        self.sent += 1
        started = time.monotonic()
        while True:
            try:
                answer = self._post(METER, {"grid_power_w": 1000 + self.sent})
                break
            except (OSError, http.client.HTTPException) as e:
                self.failed.append(repr(e))
                self.conn.close()
                assert time.monotonic() - started < 30, f"no answer in 30 s: {self.failed[-3:]}"
                time.sleep(0.1)
        self.ms.append((time.monotonic() - started) * 1000)
        assert answer == OK, answer
        self.accepted += 1

    def _post(self, path: str, body: dict) -> tuple[int, dict]:
        self.conn.request("POST", path, body=json.dumps(body).encode(), headers={
            **JSON, "Host": STATION, "Connection": "keep-alive", "Authorization": f"Bearer {self.unit['token']}"})
        response = self.conn.getresponse()  # drops the connection of an answer that says `close`
        doc = json.loads(response.read())
        self.told_to_close += self.conn.sock is None
        return response.status, doc

    def figures(self) -> dict:
        ordered = sorted(self.ms)
        return {"sent": self.sent, "accepted": self.accepted, "told_to_close": self.told_to_close,
                "failed_connections": len(self.failed), "ms_median": round(ordered[len(ordered) // 2]),
                "ms_max": round(ordered[-1])}


def test_scenario_report_each_second_on_an_idle_unit(unit, monkeypatch):
    """"Sustained feed" and "A sender never holds a connection" for one client; every answer is read and the POST after
    each closed connection works."""
    monkeypatch.setattr(test_solar, "_artifacts", _artifacts)
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    wait_lock_released(ChainEmu(unit))
    sim(unit, "/api/ev/disconnect")
    wait_kind(unit, "disconnected", 30)
    # The session that ends is written, and the energy total with it.
    wait_uptime(unit, stats(unit)["uptime_ms"] + 15_000)
    sender = _KeepAlive(unit)
    sender.step()
    ops, nvs = test_solar._flash(unit, "nvs-before")
    offset, start_ms = len(emu_log(unit)), stats(unit)["uptime_ms"]
    clock = _Clock(1.0, sender.step)
    try:
        for fed_s in range(60, FEED_S + 1, 60):  # `wait_uptime` gives up after 120 s
            wait_uptime(unit, start_ms + fed_s * 1000, step_s=1)
    finally:
        clock.stop()
    ops_after, nvs_after = test_solar._flash(unit, "nvs-after")
    figures = {**sender.figures(), "flash_ops": ops_after - ops, "heap_min_free": stats(unit)["heap"]["min_free"]}
    _figures("idle feed", figures)
    assert sender.accepted == sender.told_to_close == sender.sent >= FEED_S * 0.9, figures
    assert not sender.failed, (figures, sender.failed)
    assert ops_after == ops and nvs_after == nvs and stores(emu_log(unit)[offset:]) == [], figures
    assert readings_of(unit)["grid_power"]["value_milli"] == (1000 + sender.sent) * 1000
    assert BANNER not in emu_log(unit)[offset:]


def _answered(call, tries: list[str]) -> tuple[int, dict | None]:
    """`call()` until it is answered; a refused or cut connection is tried again 100 ms later, noted in `tries`."""
    deadline = time.monotonic() + 30
    while True:
        try:
            return call()
        except (OSError, http.client.HTTPException) as e:
            tries.append(repr(e))
            assert time.monotonic() < deadline, f"no answer in 30 s: {tries[-3:]}"
            time.sleep(0.1)


def _streams(unit) -> list[_Stream]:
    """The four event streams, once those of an earlier test are given up."""
    out: list[_Stream] = []

    def opened():
        try:
            out.append(_Stream(unit["port"]))
        except HandshakeRefused:
            pass
        return len(out) == STREAMS

    wait_until(opened, timeout_s=30, what="four event streams", step_s=0.3)
    return out


def _charge_again(unit) -> None:
    sim(unit, "/api/ev/connect")
    sim(unit, "/api/ev/request_charge")
    wait_kind(unit, "charging", CHARGE_WAIT_S)


def test_scenario_fast_senders_and_a_pause(unit):
    """"Fast senders": every report of both is answered and closed, and a pause commanded in the middle of them is
    answered and on the wire within 2 s."""
    _charge_again(unit)
    streams = _streams(unit)
    senders = [_KeepAlive(unit) for _ in range(2)]
    clocks = [_Clock(0.5, s.step) for s in senders]
    tries: list[str] = []
    try:
        time.sleep(15)
        mark, asked = unit["relay"].ms(time.monotonic()), time.monotonic()
        assert _answered(lambda: api(unit, "POST", PAUSE, {}), tries)[0] == 200
        answer_ms = (time.monotonic() - asked) * 1000
        fs_ms = unit["relay"].wait("FS", mark, 10) - mark
        time.sleep(10)
    finally:
        for clock in clocks:
            clock.stop()
        ended = [s.ended for s in streams]
        for s in streams:
            s.close()
    _figures("fast senders", {"senders": [s.figures() for s in senders], "pause_answer_ms": round(answer_ms),
                              "pause_fs_ms": round(fs_ms), "pause_tries": 1 + len(tries)})
    assert ended == [None] * STREAMS, ended
    for s in senders:
        assert s.accepted == s.told_to_close == s.sent >= 45 and not s.failed, (s.figures(), s.failed)
    assert answer_ms <= 2000 and fs_ms <= 2000, (answer_ms, fs_ms, tries)
    wait_until(lambda: sim_state(ChainEmu(unit)) == ASLEEP, timeout_s=10, what="the controller asleep")
    wait_until(lambda: api(unit, "POST", RESUME, {})[0] == 200, timeout_s=45, what="a resume accepted", step_s=2)
    wait_kind(unit, "charging", CHARGE_WAIT_S)


class _Idle:
    """A client that opens a connection, sends nothing and opens the next one when Nova closes it."""

    def __init__(self, port: int):
        self.port, self.sock = port, None

    def step(self) -> None:
        if self.sock and select.select([self.sock], [], [], 0)[0]:
            self.close()
        if not self.sock:
            self.sock = socket.create_connection(("127.0.0.1", self.port), timeout=5)

    def close(self) -> None:
        if self.sock:
            self.sock.close()
            self.sock = None


REFUSED = [  # (body, token, the answer)
    (b'{"grid_power_w":1,"grid_voltage_v":230}', None, (422, "invalid_field")),
    (b'{"grid_power_w":1}', "0" * 64, (401, "unauthorized")),
    (b'{"grid_power_w":1,"unknown":2}', None, (400, "invalid_body")),
    (b'{"battery_power_w":500001}', None, (422, "invalid_field")),
    (b'{"grid_power_w":1' + b" " * 1024 + b"}", None, (413, "body_too_large")),
]


def test_scenario_load_and_an_off(unit):
    """Module docstring, 3. The limits a user sets while the load runs reach the pilot, nothing but the user's settings and
    the energy total is stored, no pulse is late, and the Off is stored within 1000 ms and pauses the charge."""
    port, relay = unit["port"], unit["relay"]
    offset, before = len(emu_log(unit)), relay_state(ChainEmu(unit))
    stats_reset(unit)
    streams = _streams(unit)
    idle = [_Idle(port) for _ in range(2)]
    sender = _KeepAlive(unit)
    feeder = Feeder(unit["broker"], list(OVER_MQTT.values()))
    answers = {"accepted": 0, "refused": 0}
    cuts: list[str] = []
    numbers, bad = itertools.count(1), itertools.cycle(REFUSED)

    def accepted() -> None:
        body = {"battery_power_w": -next(numbers)}
        answer = _answered(lambda: report(unit, body), cuts)
        assert answer == OK, answer
        answers["accepted"] += 1

    def refused() -> None:
        body, token, expected = next(bad)
        answer = _answered(lambda: report(unit, body, token=token), cuts)
        assert code(answer) == expected, (body[:60], answer)
        answers["refused"] += 1

    clocks = [_Clock(0.5, i.step) for i in idle]
    clocks += [_Clock(1.0, sender.step), _Clock(1.0, feeder.tick), _Clock(0.3, accepted), _Clock(0.3, refused)]
    commands = []

    def command(path: str, body: dict, frame: str, timeout_s: float = 20) -> None:
        tries: list[str] = []
        mark, asked = relay.ms(time.monotonic()), time.monotonic()
        assert _answered(lambda: api(unit, "POST", path, body), tries)[0] == 200
        answered_ms = (time.monotonic() - asked) * 1000
        commands.append({"frame": frame, "answer_ms": round(answered_ms), "tries": 1 + len(tries),
                         "wire_ms": round(relay.wait(frame, mark, timeout_s) - mark)})

    try:
        mark = relay.ms(time.monotonic())
        end = time.monotonic() + FEED_S
        for amps in itertools.cycle((10, 16)):
            command(PERMANENT, {"limit_ma": amps * 1000}, f"SC {amps} V")
            time.sleep(10)
            if time.monotonic() > end and amps == 16:
                break
        text = emu_log(unit)[offset:]
        # The guest time just before the Off that is answered: an attempt that is cut takes a new one. The pause lets the
        # one free connection close and listen again.
        off_from, off_tries = [0], []

        def off():
            off_from[0] = stats(unit)["uptime_ms"]
            time.sleep(0.15)
            return api(unit, "POST", MODE, {"mode": "off"})

        off_mark, asked = relay.ms(time.monotonic()), time.monotonic()
        assert _answered(off, off_tries)[0] == 200
        off_answer_ms = (time.monotonic() - asked) * 1000
        off_fs_ms = relay.wait("FS", off_mark, 10) - off_mark
        stored_at = wait_until(lambda: stored_after(emu_log(unit)[offset:], off_from[0]), timeout_s=20,
                               what="the Off stored", step_s=0.2)
    finally:
        errors = []
        for clock in clocks:
            try:
                clock.stop()
            except Exception as e:  # noqa: BLE001 - every thread stops, then the first error shows
                errors.append(e)
        ended = [s.ended for s in streams]
        for closing in (*streams, *idle, feeder):
            closing.close()
    assert not errors, errors
    after, got = stats(unit), relay_state(ChainEmu(unit))
    pulses = [ms for ms, b in relay.commands(mark) if b == "SY"]
    pulse_gap_ms = max(b - a for a, b in zip(pulses, pulses[1:]))
    figures = {"sender": sender.figures(), **answers, "refused_connections": len(cuts), "commands": commands,
               "off_answer_ms": round(off_answer_ms), "off_tries": 1 + len(off_tries), "off_fs_ms": round(off_fs_ms),
               "off_stored_ms": stored_at - off_from[0], "rapi_gap_worst_ms": after["rapi"]["gap_worst_ms"],
               "pulse_gap_worst_ms": pulse_gap_ms, "heap_min_free": after["heap"]["min_free"],
               "stores": [s["key"] for s in stores(text)],
               "main_stack": main_stack_high_water(unit["emu_log"])}
    _figures("load", figures)
    assert ended == [None] * STREAMS, ended
    assert sender.accepted == sender.sent and answers["accepted"] >= 30 and answers["refused"] >= 30, figures
    assert set(figures["stores"]) <= {"User", "Energy"}, figures
    assert figures["stores"].count("User") <= len(commands), figures
    assert figures["off_stored_ms"] <= OFF_STORED_BOUND_MS, figures
    assert figures["rapi_gap_worst_ms"] < 2000 and after["control"]["stuck_turns"] == 0, figures
    assert got["hb_expired"] == before["hb_expired"] and pulse_gap_ms < int(got["hb_interval"]) * 1000, (got, figures)
    assert figures["heap_min_free"] >= HEAP_FLOOR and figures["main_stack"] <= STACK_BOUND, figures
    log = emu_log(unit)[offset:]
    assert DROPPED not in log and BANNER not in log and "PANIC" not in log.upper()
    wait_until(lambda: sim_state(ChainEmu(unit)) == ASLEEP, timeout_s=10, what="the controller asleep")
    # The simulator sends no `$AT`: the status follows the next `$GS`, one every 5 s.
    assert wait_kind(unit, "paused", 10)["mode"] == "off"
    wait_state(unit, "connected", 10)


# --- an update (task 6.2) ---------------------------------------------------------------------------------------------

class _Both(_KeepAlive):
    """The keep-alive sender with a report of the meter then one of the car, one per second in turn. `meter` off, the
    meter is silent. `failed_at` has the time of each connection that failed: those of the restart are expected."""

    def __init__(self, unit):
        super().__init__(unit)
        self.meter = True
        self.failed_at: list[float] = []
        self.accepted_at: list[tuple[float, str]] = []

    def step(self) -> None:
        self.sent += 1
        path, body = (METER, {"grid_power_w": 1000 + self.sent}) if self.sent % 2 else (CAR, {"soc_pct": 40 + self.sent % 50})
        if path == METER and not self.meter:
            return
        started = time.monotonic()
        while True:
            try:
                answer = self._post(path, body)
                break
            except (OSError, http.client.HTTPException):
                self.failed_at.append(time.monotonic())
                self.conn.close()
                assert time.monotonic() - started < 60, "no answer in 60 s"
                time.sleep(0.2)
        assert answer == OK, (path, answer)
        self.accepted_at.append((time.monotonic(), path))


def _settings_now(unit) -> dict:
    """What an update must keep: every setting of the inputs, of MQTT and of load shedding, and the token's status."""
    out = {"token": token_status(unit)}
    for path in (MEASUREMENTS, VEHICLE, MQTT, SHEDDING):
        status, doc = api(unit, "GET", path, session=True)
        assert status == 200, (path, status, doc)
        out[path] = {k: v for k, v in doc.items() if k not in ("readings", "status", "mqtt_state")}
    return out


def test_scenario_reports_during_an_update(unit):
    """Task 6.2. Reports are accepted all along an upload beside two streams, while MQTT yields: the meter over HTTP stays
    live, silent it falls back after the refresh delay, and it is back with the reports. No pulse is late, the heap keeps
    its floor, the update ends. The new image finds the sources and the token, but no reading: it falls back until two
    reports 5 s apart. Until it is marked valid, no source and no token can be changed."""
    emu, image = ChainEmu(unit), optional_image("NOVA_L2_OTA_B", DIST / "nova-test-esp32s3-b.bin")
    assert _answered(lambda: api(unit, "POST", MODE, {"mode": "normal"}), [])[0] == 200
    park_vehicle(emu, plugged=False)
    wait_lock_released(emu)
    put_resource(unit, VEHICLE, {**NO_TOPIC, "http_inputs": ["soc"]})
    put_shedding(unit, _shedding())
    wait_state(unit, "connected", 90)
    kept, count, start, before = _settings_now(unit), banners(emu), len(emu_log(unit)), relay_state(emu)
    # The unit can see a closed stream seconds later, at its next write: one left by the test before would be a third,
    # beside which an upload may be refused `busy` (test_stream_heap.py).
    wait_until(lambda: stats(unit)["ws"]["clients"] == 0, timeout_s=30, what="the streams of the test before closed")
    stats_reset(unit)
    streams = [_Stream(unit["port"]) for _ in range(2)]
    sender, feeder = _Both(unit), Feeder(unit["broker"], list(OVER_MQTT.values()))
    clocks = [_Clock(1.0, sender.step), _Clock(1.0, feeder.tick)]
    seen: list[dict] = []

    def poll() -> dict | None:
        """The state during the upload, kept with the readings and the heap; None once it is over."""
        try:
            state, readings, now = api(unit, "GET", "/api/v1/state")[1], get(unit)["status"], stats(unit)
        except (OSError, http.client.HTTPException):
            return None
        if not state.get("firmware_update"):
            return None
        seen.append({"at": time.monotonic(), "state": state, "mqtt": readings["state"], "stats": now})
        return state

    def shed(wanted: str) -> bool:
        state = poll()
        return bool(state) and state["shedding"]["state"] == wanted

    try:
        wait_until(lambda: api(unit, "GET", "/api/v1/state")[1]["shedding"]["state"] == "active", timeout_s=30,
                   what="shedding on the meter", step_s=0.5)
        started = time.monotonic()
        # Slow enough for a silence and a return within it.
        upload = run_upload(emu, image, login_token(emu), extra=("--limit-rate", UPLOAD_RATE))
        wait_until(poll, timeout_s=20, what="the upload admitted", step_s=0.2)
        for _ in range(8):
            assert shed("active"), seen[-1]["state"]["shedding"]
            time.sleep(1)
        sender.meter, silent = False, time.monotonic()
        wait_until(lambda: shed("fallback"), timeout_s=20, what="the fallback of a silent meter", step_s=0.3)
        fallback_s = time.monotonic() - silent
        reason = seen[-1]["state"]["shedding"]["reason"]
        sender.meter, back = True, time.monotonic()
        wait_until(lambda: shed("active"), timeout_s=20, what="shedding active again", step_s=0.3)
        recovery_s = time.monotonic() - back
        while "status" not in upload:
            poll()
            time.sleep(1)
        ended = time.monotonic()
        assert upload["status"] == 202, upload
        wait_until(lambda: banners(emu) > count, timeout_s=60, what="the restart")
        first = wait_until(lambda: api(unit, "GET", "/api/v1/state")[1], timeout_s=60, what="the new image", step_s=0.2)
        source = {**{k: "" for k in TOPICS}, "grid_power_limit_topic": "", "http_inputs": []}
        early = [code(api(unit, "PUT", MEASUREMENTS, source, session=True)),
                 code(api(unit, "PUT", VEHICLE, {**NO_TOPIC, "http_inputs": []}, session=True)),
                 code(api(unit, "POST", TOKEN, {"action": "revoke", "current_pin": TEST_PIN}, session=True))]
        wait_until(lambda: api(unit, "GET", "/api/v1/state")[1]["shedding"]["state"] == "active", timeout_s=40,
                   what="shedding on the reports of the new image", step_s=0.3)
        wait_confirmed_boot(emu, count, "b")
        time.sleep(3)
    finally:
        errors = []
        for clock in clocks:
            try:
                clock.stop()
            except Exception as e:  # noqa: BLE001 - every thread stops, then the first error shows
                errors.append(e)
        for closing in (*streams, feeder):
            closing.close()
    assert not errors, errors

    during = emu_log(unit)[start:]
    during = during[:during.find(BANNER)]
    accepted = [at for at, _ in sender.accepted_at if started <= at <= ended]
    figures = {"upload_s": round(ended - started, 1), "accepted_during": len(accepted),
               "worst_wait_s": round(max(b - a for a, b in zip(accepted, accepted[1:])), 1),
               "failed_before_the_restart": sum(at < ended for at in sender.failed_at),
               "fallback_s": round(fallback_s, 1), "recovery_s": round(recovery_s, 1),
               "restart_silence_s": round(max(b - a for (a, _), (b, _) in zip(sender.accepted_at, sender.accepted_at[1:])
                                              if b > ended), 1),
               "rapi_gap_ms": worst_gap([ms for ms, _ in tx_stamps(during)]), "pulse_gap_ms": worst_gap(pulses(during)),
               "heap_min_free": min(s["stats"]["heap"]["min_free"] for s in seen), "mqtt": sorted({s["mqtt"] for s in seen}),
               "first_state": first["shedding"]["state"]}
    _figures("update", figures)
    assert figures["failed_before_the_restart"] == 0 and figures["worst_wait_s"] <= 4, (figures, sender.failed_at)
    assert reason == "input_stale" and 6 <= fallback_s <= 13 and 5 <= recovery_s <= 13, figures
    assert figures["mqtt"][-1] == "yielded", figures
    assert figures["rapi_gap_ms"] < 2000 and relay_state(emu)["hb_expired"] == before["hb_expired"], figures
    assert 0 < figures["pulse_gap_ms"] < int(before["hb_interval"]) * 1000, figures
    assert figures["heap_min_free"] >= HEAP_FLOOR, figures
    assert first["shedding"]["state"] == "fallback" and _input(first)["status"] != "live", first["shedding"]
    assert early == [(409, "image_not_confirmed")] * 3, early
    assert _settings_now(unit) == kept
    assert _answered(lambda: report(unit, {"soc_pct": 77}, CAR), []) == OK
    assert api(unit, "GET", VEHICLE, session=True)[1]["readings"]["soc"]["value_milli"] == 77_000
