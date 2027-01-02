"""L2: the encrypted session with the MQTT broker (change `m6-mqtt-tls`, tasks 3.2 and 4.1 to 4.3; spec `mqtt`; design D1
and D3 to D7), on `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator
simulator, a vehicle charging) and a Mosquitto broker that asks for a user and a password, with a TLS 1.3 listener under
a private authority. Two units, one after the other: the single-core image first, then the other one, in file order.

The unit reaches every server through `_Tap`, a forwarder that keeps what the unit sends, and can hold what the server
answers: the handshake then lasts as long as the test wants. Where the certificate is refused, the server behind it is
Python's `ssl`, which would read a CONNECT if the unit sent one.

Not here: an expired certificate, a self-signed broker, the waits between two attempts, the 5 minutes after a reset
during an attempt and the sizes of the records, in host tests (`crates/tls-client/tests`, `api::mqtt::reconnect`); a
broker in clear and an image on trial, in `test_mqtt_certificate.py`; an Off whose store collects during a handshake, in
`test_tls_timing.py`, on the same `tls.rs`.

The times are not the board's: esp-emu computes the curves faster (`test_tls_timing.py`). L2 evidence only. Switched on
by NOVA_L2_MQTT=1 (with HTTP, CONTROL and AUGMENT, and the time server of NOVA_L2_SNTP_PORT), esp32s3 only. Logs in
`artifacts/mqtt-tls/`, figures on the output.
"""
import contextlib
import json
import os
import re
import socket
import subprocess
import threading
import time
from pathlib import Path

import pytest
from cryptography import x509
from cryptography.hazmat.primitives import serialization

from console_support import api, emu_log, login, state, stats, wait_kind
from http_input_support import issue, report, sources
from margins import EMU_SLACK_S
from mqtt_support import (BASE, CLIENT_ID, GATEWAY, MQTT, PASSWORD, TOPICS, USER, Broker, nvs_args, put, put_resource,
                          readings_of, settings, split, states_in_log, status_of, wait_reading, wait_state)
from ports import free_port
from shedding_support import put_shedding
from sntp_server import SntpServer
from test_flash_churn import stored_after
from test_http import wait_until
from test_languages import PATH as LANGUAGES
from test_mqtt_certificate import CERTIFICATE, P256, REQUESTED, _held_store, _hold, _sessions, _store
from test_mqtt_off_store import _Stream
from test_mqtt_yield import _answer, _open_upload
from test_reset import BANNER, CHARGE_WAIT_S, chain_unit
from test_session_history import _in_order, _restart, _wait_line, _wait_up
from tls_support import (CHANGE_CIPHER, DATA, FIXTURES, HANDSHAKE, P384_ROOT, Issuer, Server, boots, fixture,
                         tls_server)

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

AVAILABILITY = f"{BASE}/availability"
LIMIT = f"{BASE}/current_limit_ma"
METER = TOPICS["grid_power_topic"]
SNTP_PORT = int(os.environ.get("NOVA_L2_SNTP_PORT", "12123"))
ROOT = (FIXTURES / "root-p384.der").read_bytes()
HELD = "mqtt: reset during an encrypted attempt"
OFF_STORED_MS = 2000  # design, a store during an opening
ONE_GO_MS = 1200  # the longest computation of a handshake (`m6-tls-client` D1b)
OVERRUN_DELAY_S = 10
# Words of a CONNECT, and what it holds.
SECRETS = [b"MQTT", *(text.encode() for text in (USER, PASSWORD, CLIENT_ID, BASE))]


def _artifacts(name: str) -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt-tls" / name


class _Tap(Server):
    """Forwards a connection of the unit to `target`, a port of the host; `seen["data"]` is what the unit sent. `hello` is
    set once it sent something, and what the server answers waits for `answer`."""

    def __init__(self, target: int):
        self.target = target
        self.hello, self.answer = threading.Event(), threading.Event()
        self.answer.set()
        self.socks: list[socket.socket] = []
        super().__init__(self._forward)

    def _forward(self, unit, seen) -> None:
        unit.settimeout(None)
        with socket.create_connection(("127.0.0.1", self.target)) as server:
            self.socks += [unit, server]
            back = threading.Thread(target=self._pump, args=(server, unit), daemon=True)
            back.start()
            self._pump(unit, server, seen)
            back.join(10)

    def _pump(self, source, sink, seen=None) -> None:
        try:
            while chunk := source.recv(4096):
                if seen is not None:
                    seen["data"] += chunk
                    self.hello.set()
                else:
                    self.answer.wait(60)
                sink.sendall(chunk)
        except OSError:
            pass
        for s in (source, sink):
            try:
                s.shutdown(socket.SHUT_RDWR)
            except OSError:
                pass

    def cut(self) -> None:
        """The connections end, and the next one is awaited with `hello`."""
        self.hello.clear()
        while self.socks:
            with contextlib.suppress(OSError):
                self.socks.pop().shutdown(socket.SHUT_RDWR)


def _kinds(sent: bytes) -> list[int]:
    """The record types of what the unit sent, whole records but for the last one."""
    kinds, at = [], 0
    while at < len(sent):
        assert sent[at + 1:at + 2] in (b"\x03", b""), f"no TLS record at {at}: {sent[at:at + 16]!r}"
        kinds.append(sent[at])
        at += 5 + int.from_bytes(sent[at + 3:at + 5], "big")
    return kinds


def _nothing_in_clear(tap: _Tap) -> None:
    """Every connection is TLS from its first byte, and encrypted after the ClientHello."""
    assert tap.connections
    for seen in tap.connections:
        sent = seen["data"]
        kinds = _kinds(sent)
        assert kinds[:1] in ([HANDSHAKE], []) and HANDSHAKE not in kinds[1:], kinds
        assert set(kinds[1:]) <= {CHANGE_CIPHER, DATA}, kinds
        assert not [word for word in SECRETS if word in sent]


def _memory(unit) -> tuple[int, int]:
    """(what the session holds, what is free)."""
    return int(re.findall(r"mqtt: session holds (\d+) B", emu_log(unit))[-1]), _free(unit)


def _refused(unit, port: int, error: str, **over) -> _Tap:
    """The unit is pointed at `port` and gives up with `error`, not connected. The closed tap."""
    with _Tap(port) as tap:
        put(unit, _encrypted(unit, tap, **over))

        def given_up():
            status = wait_state(unit, "backoff", 60)
            return status if status["last_error"] == error else None

        wait_until(given_up, timeout_s=90, what=f"the error {error}", step_s=1)
        assert tap.connections[-1]["done"].wait(30), "the connection is still open"
    return tap


def _encrypted(unit, tap: _Tap, **over) -> dict:
    return settings(unit["broker"], port=tap.port, tls=True, accept_commands=True, **over)


def _attempt(unit, tap: _Tap) -> int:
    """New settings start an attempt: back once its ClientHello is at `tap`. The guest time at which it began."""
    tap.hello.clear()
    mark = len(emu_log(unit))
    put_resource(unit, MQTT, split(_encrypted(unit, tap))[0])
    assert tap.hello.wait(30), "no ClientHello"
    return _time_of(unit, "connecting", mark)


def _time_of(unit, name: str, mark: int, timeout_s: float = 30) -> int:
    """The guest time of the first `mqtt: <name>` of the console after `mark`."""
    return wait_until(lambda: next((ms for ms, s in states_in_log(emu_log(unit)[mark:]) if s == name), None),
                      timeout_s=timeout_s, what=f"mqtt: {name}", step_s=0.1)


def _free(unit) -> int:
    """The highest of 2 s: a request that ends holds some KB."""
    levels = []
    for _ in range(5):
        levels.append(stats(unit)["heap"]["free"])
        time.sleep(0.4)
    return max(levels)


# --- one core -------------------------------------------------------------------------------------------------------

def test_scenario_charger_during_a_handshake_on_one_core():
    """Task 4.3, one unit and one step after the other, each once the ClientHello of a handshake with three P-384
    signatures and a P-384 proof has reached the broker: `mqtt` "Overrun signal during a handshake", `config` "An Off while an
    encrypted connection opens", "Upload during an encrypted handshake" and "Restart requested"."""
    image = Path(os.environ.get("NOVA_L2_SINGLE_IMAGE", ""))
    figures = {}
    with SntpServer(SNTP_PORT, ["good"]), Broker(auth=True, tls=fixture("server-p384")) as broker, \
         _Tap(broker.tls_port) as tap:
        args, secrets = nvs_args(broker)
        with chain_unit(image, _artifacts("one-core"), emu_timeout="1200s", nvs_args=("--sntp-server", GATEWAY, *args),
                        secrets=secrets) as unit:
            unit["broker"] = broker
            _store(unit, ROOT)
            issue(unit)
            put_shedding(unit, {"enabled": True, "power_limit_w": 9000, "current_limit_ma": None, "refresh_delay_s": 60,
                                "fallback": "min", "rise_filter_s": 0})
            sources(unit, ("grid_power", "grid_overrun"), grid_overrun_delay_s=OVERRUN_DELAY_S)
            put_resource(unit, MQTT, split(_encrypted(unit, tap))[0])
            wait_state(unit, "connected", 60)
            wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
            # 6 A without a reading, in a state newer than the handshake. The cap then rises when a report comes.
            wait_until(lambda: state(unit)["limits"]["permitted_ma"] == 6000, timeout_s=30, what="6 A without a reading")
            wait_until(lambda: report(unit, {"grid_power_w": 4000})[0] == 200
                       and state(unit)["limits"]["permitted_ma"] > 10_000, timeout_s=60, what="more than 10 A", step_s=3)

            # The signal: the connection is lost, so the readings stay, and the next handshake comes by itself.
            tap.cut()
            assert tap.hello.wait(30), "no ClientHello"
            mark, sent = len(emu_log(unit)), time.monotonic()
            assert report(unit, {"grid_power_w": 4000, "grid_overrun": True})[0] == 200
            figures["signal_accepted_ms"] = round((time.monotonic() - sent) * 1000)
            wait_until(lambda: state(unit)["limits"]["permitted_ma"] == 6000, timeout_s=30, what="6 A", step_s=0.1)
            figures["signal_acts_ms"] = round((time.monotonic() - sent) * 1000)
            assert _time_of(unit, "connected", mark), "the handshake did not end well"
            most_ms = (OVERRUN_DELAY_S + 1 + EMU_SLACK_S) * 1000 + ONE_GO_MS
            assert OVERRUN_DELAY_S * 1000 - 500 <= figures["signal_acts_ms"] <= most_ms, figures

            # The Off, stored before the handshake ends: it goes first (`m6-tls-client` D1b).
            mark = len(emu_log(unit))
            began = _attempt(unit, tap)
            assert api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})[0] == 200
            opened = _time_of(unit, "connected", mark)
            stored = wait_until(lambda: stored_after(emu_log(unit)[mark:], began), timeout_s=30, what="the Off stored")
            figures.update(off_stored_ms=stored - began, handshake_ms=opened - began)
            assert stored - began <= OFF_STORED_MS, figures

            wait_until(lambda: state(unit)["status"]["kind"] == "paused", timeout_s=30, what="the end of the charge")

            # An update: it gets the memory, then it is refused for what it holds, and the session is back. The answer of
            # the broker is held here and below: on a busy machine the handshake would be over before the request.
            tap.answer.clear()
            began = _attempt(unit, tap)
            mark = len(emu_log(unit))
            with _open_upload(unit, length=100_000) as upload:
                figures["yielded_ms"] = _time_of(unit, "yielded", mark) - began
                assert "mqtt: connected" not in emu_log(unit)[mark:], "the handshake was over: nothing tested"
                upload.sendall(b"\x00" * 1024)
                answer = _answer(upload, 30)
            assert answer and b"invalid_image" in answer, answer
            tap.answer.set()
            wait_state(unit, "connected", 30)

            # A restart: the attempt ends, and the next start does not take it for a broker that resets Nova.
            tap.answer.clear()
            _attempt(unit, tap)
            old = _restart(unit)
            tap.answer.set()
            asked = int(re.search(rf"^\s*(\d+) .*{re.escape(REQUESTED)}", old, re.M).group(1))
            ended = [ms for ms, s in states_in_log(old) if s == "backoff" and ms >= asked]
            figures["ended_after_the_restart_was_asked_ms"] = ended[0] - asked if ended else None
            print(json.dumps(figures))
            assert ended and ended[0] - asked <= ONE_GO_MS, figures
            login(unit)
            wait_state(unit, "connected", 60)
            assert HELD not in emu_log(unit) and boots(emu_log(unit)) == 2
    _nothing_in_clear(tap)


# --- two cores, one unit, in file order -----------------------------------------------------------------------------

@pytest.fixture(scope="module")
def unit():
    artifacts = _artifacts("main")
    issuer = Issuer(_artifacts("certificates"))
    issuer.issue("broker", "root-p384")
    issuer.issue("elsewhere", "root-p384", names=(x509.DNSName("elsewhere.test"),))
    with SntpServer(SNTP_PORT, ["silent"]) as sntp, \
         Broker(auth=True, tls=issuer.chain("broker")) as home, home.subscribe(f"{BASE}/#") as sub:
        args, secrets = nvs_args(home)
        with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), artifacts, emu_timeout="1800s",
                        nvs_args=("--sntp-server", GATEWAY, *args), secrets=secrets) as chain:
            sub.wait(AVAILABILITY, "online", timeout_s=90)
            yield {**chain, "broker": home, "sub": sub, "issuer": issuer, "sntp": sntp}


def _error(unit, error: str, timeout_s: float = 30) -> None:
    wait_until(lambda: (s := status_of(unit))["last_error"] == error and s["state"] == "backoff", timeout_s=timeout_s,
               what=f"the error {error}", step_s=0.2)


def test_scenario_no_clock_then_the_right_certificate(unit):
    """`mqtt` "House without a clock" and "Clock set after the start": under an authority the dates cannot be checked; the
    broker's own certificate needs none; the authority again, and the session opens within 5 s of the clock being set."""
    sub = unit["sub"]
    leaf = x509.load_pem_x509_certificate((unit["issuer"].directory / "broker.pem").read_bytes())
    with _Tap(unit["broker"].tls_port) as tap:
        _store(unit, ROOT)
        put(unit, _encrypted(unit, tap))
        _error(unit, "clock_not_set")
        mark = sub.mark()
        _store(unit, leaf.public_bytes(serialization.Encoding.DER))
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=30)
        assert state(unit)["clock"]["state"] != "synced"
        mark = sub.mark()
        _store(unit, ROOT)
        _error(unit, "clock_not_set")
        unit["sntp"].behaviours[:] = ["good"]
        wait_until(lambda: state(unit)["clock"]["state"] == "synced", timeout_s=130, what="the clock set", step_s=0.2)
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=5 + EMU_SLACK_S)
    _nothing_in_clear(tap)


def test_scenario_private_broker_without_its_certificate(unit):
    """`mqtt` "Self-signed broker, nothing stored", with a private authority: the broker is refused, and nothing was sent
    to it."""
    assert api(unit, "DELETE", CERTIFICATE, {}, session=True)[0] == 200
    with tls_server(*unit["issuer"].chain("broker")) as server:
        tap = _refused(unit, server.port, "tls_certificate")
        assert not any(seen["data"] for seen in server.connections), "the server read something"
    _nothing_in_clear(tap)


def test_scenario_connected_under_a_private_authority(unit):
    """`mqtt` "Encrypted session" and "Private authority": connected at once when its certificate is stored, readings and
    commands pass, what the unit says is published, a burst of readings is taken and no word is readable on the way."""
    broker, sub = unit["broker"], unit["sub"]
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
    with _Tap(broker.tls_port) as tap:
        put(unit, _encrypted(unit, tap))
        mark = sub.mark()
        _store(unit, ROOT)
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=60)
        wait_state(unit, "connected", 20)

        broker.publish(METER, "1234")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_234_000)
        for limit in ("10000", "16000"):
            mark = sub.mark()
            broker.publish(f"{BASE}/set/current_limit_ma", limit)
            sub.wait(LIMIT, limit, mark=mark, timeout_s=10)
            assert state(unit)["limits"]["permanent_ma"] == int(limit)
        opened = len(tap.connections)
        subprocess.run(["docker", "exec", "-i", broker.name, "mosquitto_pub", *broker._auth(), "-t", METER, "-l"],
                       input="\n".join(map(str, range(1000, 1600))), text=True, check=True, capture_output=True, timeout=30)
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_599_000)
        encrypted = _memory(unit)
        assert wait_state(unit, "connected", 1) and len(tap.connections) == opened, "the session did not last"

        mark = sub.mark()
        put(unit, settings(broker, tls=False))  # ends it in order
        offline = sub.wait(AVAILABILITY, "offline", mark=mark, timeout_s=10)
        sub.wait(AVAILABILITY, "online", mark=sub.messages.index(offline), timeout_s=40)
        wait_state(unit, "connected", 20)
    clear = _memory(unit)
    print(f"held and free once connected: encrypted {encrypted}, clear {clear}")
    # What an update counts as MQTT's is what the heap gives back.
    assert abs((clear[1] - encrypted[1]) - (encrypted[0] - clear[0])) <= 128, (encrypted, clear)
    _nothing_in_clear(tap)
    assert DATA in _kinds(tap.connections[-1]["data"])


@pytest.mark.parametrize("server", ["authority", "name"])
def test_scenario_wrong_authority_and_wrong_name(unit, server):
    """`mqtt` "Public certificate while another one is stored", with an authority made here, and "Stored authority, wrong
    name": both are refused before the CONNECT."""
    chain = fixture("server-rsa") if server == "authority" else unit["issuer"].chain("elsewhere")
    with tls_server(*chain) as refused:
        tap = _refused(unit, refused.port, "tls_certificate")
        assert not any(seen["data"] for seen in refused.connections), "the server read something"
    _nothing_in_clear(tap)


def test_scenario_certificate_replaced(unit):
    """`mqtt` "Replaced while connected", "Wrong certificate for a day", and a replacement during a handshake, which is then
    held through its first step: no CONNECT follows. With four pages open from the middle on: over 50 refused brokers
    give all their memory back, and the right one is connected to beside them (D7)."""
    broker, sub = unit["broker"], unit["sub"]
    with _Tap(broker.tls_port) as tap:
        mark = sub.mark()
        put(unit, _encrypted(unit, tap))
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=60)
        wait_state(unit, "connected", 20)
        broker.publish(METER, "1234")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_234_000)
        mark = sub.mark()
        _store(unit, P256)
        answered = time.monotonic()
        gone = sub.wait(AVAILABILITY, "offline", mark=mark, timeout_s=10)
        assert gone.at - answered <= 1, f"the session ended {gone.at - answered:.1f} s after the store"
        broker.publish(METER, "4321")
        _error(unit, "tls_certificate")
        assert readings_of(unit)["grid_power"] is None

        sessions = len(_sessions(unit))
        _store(unit, ROOT)
        wait_until(lambda: len(_sessions(unit)) > sessions, timeout_s=30, what="the session back")
        tap.answer.clear()
        _attempt(unit, tap)
        sessions = len(_sessions(unit))
        with _held_store(unit, P256, 1500) as (start, answers):
            tap.answer.set()
            _wait_line(unit, "mqtt: backoff", start, timeout_s=10)
            assert not answers, "the store ended before the handshake: nothing tested"
        _hold(unit, 0)
        assert "tls: " not in emu_log(unit)[start:].split("mqtt: backoff")[0], "the handshake failed: nothing tested"
        _wait_line(unit, "unknown authority", start, timeout_s=10)
        _in_order(emu_log(unit)[start:], "hooks: certificate erase held", "mqtt: backoff",
                  "hooks: certificate mark held", "unknown authority")
        assert len(_sessions(unit)) == sessions, "a CONNECT was sent"

        streams = [_Stream(unit["port"]) for _ in range(4)]
        try:
            before, began = _free(unit), time.monotonic()
            for _ in range(51):
                mark = len(emu_log(unit))
                _attempt(unit, tap)
                _wait_line(unit, "session ended: TlsCertificate", mark, timeout_s=20)
            took, after = time.monotonic() - began, _free(unit)
            print(f"51 refused brokers in {took:.0f} s: {before} B free before, {after} B after")
            assert after >= before - 512
            mark = sub.mark()
            _store(unit, ROOT)
            sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=30)
            print(f"connected beside four event streams: {_free(unit)} B free")
            assert not [s.ended for s in streams if s.ended], "an event stream ended"
        finally:
            for s in streams:
                s.close()
    _nothing_in_clear(tap)


def test_scenario_language_then_reset_during_a_handshake(unit):
    """A language asked while the broker does not answer a handshake gets the memory, and the session opens after it. Then
    Nova resets at that moment (`mqtt` "Broker that resets Nova"): the next start says so and opens no connection, until
    new settings."""
    with _Tap(unit["broker"].tls_port) as tap:
        assert api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})[0] == 200
        wait_until(lambda: state(unit)["status"]["kind"] != "charging", timeout_s=30, what="the end of the charge")
        # No server there: the addition fails at its connection, its memory taken.
        nowhere = {"address": GATEWAY, "port": free_port(), "authority": P384_ROOT}
        assert api(unit, "POST", "/debug/update-site", nowhere)[0] == 200
        tap.answer.clear()
        _attempt(unit, tap)
        mark = len(emu_log(unit))
        status, doc = api(unit, "PUT", LANGUAGES + "de", timeout=60)
        assert (status, doc["error"]["code"]) == (502, "download_failed") and doc["error"]["reason"] != "memory", doc
        assert _time_of(unit, "yielded", mark)
        tap.answer.set()
        wait_state(unit, "connected", 30)

        tap.answer.clear()
        _attempt(unit, tap)
        banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
        with contextlib.suppress(OSError, AssertionError):
            api(unit, "POST", "/debug/panic", {}, timeout=5)
        tap.answer.set()
        opened = len(tap.connections)
        _wait_up(unit, banners, start)
        _wait_line(unit, HELD, start, timeout_s=10)
        login(unit)
        time.sleep(8)
        assert len(tap.connections) == opened and status_of(unit)["state"] == "backoff", "an attempt"
        _attempt(unit, tap)
        wait_state(unit, "connected", 30)
    _nothing_in_clear(tap)
