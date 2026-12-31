"""L2: the encrypted connections of `tls.rs` (change `m6-tls-client` task 3.1; specs `tls-client` and `rfid-access`
"A transfer with the reader is not cut"), through `POST /debug/tls` of a test image. The bounds on the Off, the RAPI
gap, core 0 and the stack are in test_tls_timing.py (task 3.2).

One station unit (esp-emu, the `test` image, the `l2` fixture with access by badge and an enabled MQTT record) for
the module, a Mosquitto broker, an SNTP responder that stays silent until the first tests have run, and the servers of
`tls_support` on the host. No controller: a connection needs none. The last connection of the module checks that the
unit never panicked.

Four behaviours of `embedded-tls` 0.19.0 miss the specs; their tests assert the specs and end as `xfail` only on
that very symptom: a restart of the Wi-Fi board (design D1, upstream issue #243; on a second unit), a handshake record
with nothing in it or a session ticket in clear, passed over, and a Finished before the certificate, taken. Any other
failure fails.

Two cases need a network that esp-emu's `user` mode cannot give: it acknowledges TCP itself and has no link to cut.
They run the unit on a `tap` in a network namespace (`tls_netns.py`, `unshare -Urn`, `nft`) and only with
NOVA_L2_TLS_STALL=1: GitHub's runners refuse unprivileged user namespaces (AppArmor), so CI does not set it.

L2 evidence only: esp-emu's network and clock, OpenSSL and a server written for these tests. Switched on by
NOVA_L2_HTTP=1, NOVA_L2_MQTT=1 and NOVA_L2_SNTP=1 (ci-run.sh sets them on esp32s3).
"""
import contextlib
import http.client
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, login, pytest_missing, stats, try_state
from mqtt_support import TOPICS, Broker, nvs_args, put, settings, wait_reading, wait_state
from nvs_support import copy_with_nvs, nova_nvs_image
from rfid_support import BADGE_A, FAILED_LINE, KNOWN_LINE, present, reader
from sntp_server import SntpServer
from test_http import STATION, Emu, _info_ok, wait_until
from tls_support import (ALERT, CHANGE_CIPHER, DATA, GATEWAY, HANDSHAKE, HOST, LETS_ENCRYPT, P384_ROOT, PAYLOAD,
                         Issuer, Server, boots, connect, fixture, message, raw_server, silent, tls_server)

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_SNTP") != "1", reason="NOVA_L2_SNTP not set"),
]

HEAP_PER_CONNECTION = 16_384  # spec "A connection has a bounded cost"
HANDSHAKE_MS = 15_000  # spec "A handshake never delays the charger"
# What two reads of the free heap with no connection open may differ by (an HTTP connection closing).
HEAP_NOISE = 512
# What the servers of raw bytes send: a P-256 leaf, whose proofs they can write (`authority=P384_ROOT`).
RAW_CHAIN, RAW_KEY = fixture("server-p256")
TICKET = message(4, b"\x00\x00\x00\x09\x00\x00\x00\x01\x00\x00\x01\x07\x00\x00")  # NewSessionTicket


def _artifacts() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "tls-client"
    base.mkdir(parents=True, exist_ok=True)
    return base


def _figures(name: str, figures: dict) -> None:
    line = f"3.1 {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


def _image() -> Path:
    path = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not path.is_file():
        pytest_missing(f"firmware image not found: {path}")
    if os.environ.get("NOVA_L2_CHIP", "esp32s3") != "esp32s3":
        pytest.skip("esp32s3 only: the station network of esp-emu")
    for tool in ("esp-emu", "docker", "cargo"):
        if shutil.which(tool) is None:
            pytest_missing(f"{tool} not on PATH")
    return path


@contextlib.contextmanager
def _unit(name: str, behaviour: str = "good"):
    """A station unit with its broker and its time server (`behaviour`: what that one answers, at first)."""
    image = _image()
    workdir = _artifacts() / name
    shutil.rmtree(workdir, ignore_errors=True)
    workdir.mkdir(parents=True)
    with Broker() as broker, SntpServer(int(os.environ.get("NOVA_L2_SNTP_PORT", "12123")), [behaviour]) as sntp:
        args, _ = nvs_args(broker)
        nvs = nova_nvs_image(workdir, name, ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", GATEWAY,
                                             "--rfid", "required", *args])
        emu = Emu("esp32s3", copy_with_nvs(image, workdir, name, nvs), workdir / "emu.log", timeout_s=3600)
        try:
            wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=120, what="HTTP on the station address")
            u = {"port": emu.port, "emu_log": emu.log, "auth": {}, "broker": broker, "sntp": sntp,
                 "issuer": Issuer(workdir / "certs")}
            login(u)
            wait_state(u, "connected", 90)
            yield u
        finally:
            emu.stop()


@pytest.fixture(scope="module")
def unit():
    with _unit("unit", "silent") as u:
        yield u
        assert boots(emu_log(u)) == 1, "the unit restarted"


def _clock(u) -> None:
    """The time server answers from now on; returns once a certificate's dates can be checked."""
    if u.get("clock"):
        return
    u["sntp"].behaviours[:] = ["good"]
    with tls_server(*fixture("server-rsa")) as server:
        wait_until(lambda: connect(u, server.port)["error"] != "clock_not_set", timeout_s=400, step_s=3,
                   what="the clock set")
    u["clock"] = True


@pytest.fixture
def clocked(unit):
    _clock(unit)
    return unit


def _opened(doc: dict, sent: int = 16, received: int = 16) -> dict:
    assert doc["error"] is None, doc
    assert doc["sent"] == sent and doc["received"] >= received, doc
    return doc


def _refused(doc: dict, error: str, reason: str | None = None) -> dict:
    assert doc["error"] == error and (reason is None or doc["reason"] == reason), doc
    assert doc["sent"] == 0 and doc["received"] == 0, doc
    return doc


def _serve_and_refuse(u, chain_key, error: str, reason: str | None = None, **kw) -> dict:
    """OpenSSL sends `chain_key`; the unit refuses it and the server gets no data."""
    with tls_server(*chain_key) as server:
        doc = _refused(connect(u, server.port, **kw), error, reason)
        assert server.last()["data"] == b""
    return doc


# --- the time ------------------------------------------------------------------------------------------------------

def test_scenario_start_without_a_time_server(unit):
    with Server(silent) as server:
        _refused(connect(unit, server.port), "clock_not_set", "the clock is not set")
        assert server.last()["data"] == b"", "a byte went to the server without the time"
    assert unit["sntp"].requests, "no time server was asked"


def test_scenario_time_received(clocked):
    with tls_server(*fixture("server-rsa")) as server:
        _opened(connect(clocked, server.port))


# --- what is accepted ----------------------------------------------------------------------------------------------

def test_scenario_valid_server(clocked):
    with tls_server(*fixture("server-rsa"), send=4096, reply=20_000) as server:
        doc = _opened(connect(clocked, server.port, send=4096, read=20_000), 4096, 20_000)
        assert server.last()["data"] == b"x" * 4096
    assert doc["signatures"] == 2, doc
    taken = doc["heap_before"] - doc["heap_low"]
    assert 0 < taken <= HEAP_PER_CONNECTION, doc
    assert doc["heap_after"] >= doc["heap_before"] - HEAP_NOISE, doc
    _figures("valid server", {**doc, "heap_taken": taken})


def test_scenario_second_connection(clocked):
    with tls_server(*fixture("server-rsa")) as server:
        doc = _opened(connect(clocked, server.port))
    assert doc["second"] == "busy", doc


def test_scenario_p384_chain(clocked):
    for name, signatures in (("server-p256", 1), ("server-p384", 3)):
        with tls_server(*fixture(name)) as server:
            doc = _opened(connect(clocked, server.port, authority=P384_ROOT))
        assert doc["signatures"] == signatures, (name, doc)
        _figures(name, {"handshake_ms": doc["handshake_ms"], "stack": doc["stack"]})


def test_scenario_broker_reached_by_address(clocked):
    with tls_server(*fixture("server-rsa")) as server:
        _opened(connect(clocked, server.port, host=GATEWAY))


# --- what is refused -----------------------------------------------------------------------------------------------

def test_scenario_server_limited_to_tls_1_2(clocked):
    with tls_server(*fixture("server-rsa"), tls12=True) as server:
        _refused(connect(clocked, server.port), "tls_handshake")
        assert server.last()["data"] == b""


def test_scenario_unsupported_signature(clocked):
    _serve_and_refuse(clocked, fixture("server-sha1"), "tls_certificate", "unsupported signature or key")
    issuer = clocked["issuer"]
    issuer.issue("ed25519-authority", "root-p384", authority=True, ed25519=True)
    issuer.issue("ed25519-leaf", "ed25519-authority", digest=None)
    _serve_and_refuse(clocked, issuer.chain("ed25519-leaf", "ed25519-authority"), "tls_certificate",
                      "unsupported signature or key", authority=P384_ROOT)


def test_scenario_another_host_name(clocked):
    _serve_and_refuse(clocked, fixture("server-rsa"), "tls_certificate", "wrong name", host="other.test")


def test_scenario_name_in_the_common_name_only(clocked):
    issuer = clocked["issuer"]
    issuer.issue("common-name", "root-p384", names=(), subject=HOST)
    _serve_and_refuse(clocked, issuer.chain("common-name"), "tls_certificate", "wrong name", authority=P384_ROOT)


def test_scenario_expired_certificate(clocked):
    _serve_and_refuse(clocked, fixture("server-expired"), "tls_certificate", "expired")


def test_scenario_unknown_authority(clocked):
    for authority in (P384_ROOT, LETS_ENCRYPT):
        _serve_and_refuse(clocked, fixture("server-rsa"), "tls_certificate", "unknown authority", authority=authority)


def test_scenario_refused_certificate(clocked):
    """Spec "Nothing secret in the log": the host and the reason, never the data."""
    with tls_server(*fixture("server-rsa")) as server:
        _opened(connect(clocked, server.port))
    _serve_and_refuse(clocked, fixture("server-expired"), "tls_certificate", "expired")
    text = emu_log(clocked)
    assert f"tls: {HOST}: handshake: tls_certificate (expired)" in text
    assert PAYLOAD.decode() not in text and "x" * 16 not in text
    assert "PRIVATE KEY" not in text


def test_scenario_copied_certificate(clocked):
    def script(session, seen):
        session.flight(RAW_CHAIN, None)  # the proof with a key of nobody's

    with raw_server(script) as server:
        _refused(connect(clocked, server.port, authority=P384_ROOT), "tls_handshake", "no proof of the key")
        assert server.last()["data"] == b""


@pytest.mark.parametrize("left_out", ["certificate and proof", "certificate", "proof"])
def test_scenario_server_that_sends_no_certificate(clocked, left_out):
    def script(session, seen):
        session.server_hello()
        messages = session.encrypted_extensions()
        if "certificate" not in left_out:
            messages += session.certificate(RAW_CHAIN)
        if "proof" not in left_out:
            messages += session.certificate_verify(RAW_KEY)
        messages += session.finished()
        session.seal(HANDSHAKE, messages)
        session.open_session()

    with raw_server(script) as server:
        _refused(connect(clocked, server.port, authority=P384_ROOT), "tls_handshake")
        assert server.last()["data"] == b""


def test_scenario_server_recorded_earlier(clocked):
    recorded = bytearray()

    def record_one(session, seen):
        session.flight(RAW_CHAIN, RAW_KEY)
        recorded.extend(session.out)
        session.send()
        session.client_finished()
        session.seal(DATA, PAYLOAD[:16])
        recorded.extend(session.out)

    def play_back(sock, seen):
        sock.recv(4096)
        sock.sendall(bytes(recorded))
        while chunk := sock.recv(4096):
            seen["data"] += chunk

    with raw_server(record_one) as server:
        _opened(connect(clocked, server.port, authority=P384_ROOT))
    with Server(play_back) as server:
        doc = _refused(connect(clocked, server.port, authority=P384_ROOT), "tls_handshake", "record not decrypted")
        # The client's own records after its hello: an alert at most, no data.
        assert len(server.last()["data"]) < 64, doc


# --- records in clear, out of place, broken ------------------------------------------------------------------------

def _in_open_session(u, inject) -> dict:
    """A good handshake, then `inject(session)` and data: the connection has to end before the data."""

    def script(session, seen):
        session.flight(RAW_CHAIN, RAW_KEY)
        session.send()
        session.client_finished()
        inject(session)
        session.seal(DATA, PAYLOAD[:16])

    with raw_server(script) as server:
        return connect(u, server.port, authority=P384_ROOT)


def _in_the_flight(u, order) -> dict:
    """A handshake whose encrypted messages are those of `order(session)`."""

    def script(session, seen):
        session.server_hello()
        order(session)
        session.open_session()
        session.seal(DATA, PAYLOAD[:16])

    with raw_server(script) as server:
        return connect(u, server.port, authority=P384_ROOT)


IN_CLEAR = {
    "close_notify": lambda s: s.clear(ALERT, b"\x01\x00"),
    "fatal alert": lambda s: s.clear(ALERT, b"\x02\x28"),
    "change cipher spec": lambda s: s.clear(CHANGE_CIPHER, b"\x01"),
    "data": lambda s: s.clear(DATA, b"\x07" * 50),
    "a session ticket": lambda s: s.clear(HANDSHAKE, TICKET),
}


def _ended(doc: dict) -> None:
    """The handshake opened, then an error before a byte of the server's data."""
    assert doc["error"] == "exchange" and doc["received"] == 0, doc


@pytest.mark.parametrize("what", IN_CLEAR)
def test_scenario_record_in_clear_in_an_open_session(clocked, what):
    """Another handshake message in clear restarts the board: `test_scenario_record_in_clear_that_restarts`."""
    doc = _in_open_session(clocked, IN_CLEAR[what])
    _passed_over(what, doc)
    _ended(doc)


def _flight(*kinds):
    """The server's messages in the order of `kinds`, in one record; `say` for one that does not belong there."""
    def order(session):
        said = {"ee": session.encrypted_extensions, "cert": lambda: session.certificate(RAW_CHAIN),
                "proof": lambda: session.certificate_verify(RAW_KEY), "fin": session.finished}
        session.seal(HANDSHAKE, b"".join(said[k]() if isinstance(k, str) else session.say(k) for k in kinds))

    return order


def _record_between(put):
    def order(session):
        session.seal(HANDSHAKE, session.encrypted_extensions())
        put(session)
        session.seal(HANDSHAKE, session.certificate(RAW_CHAIN) + session.certificate_verify(RAW_KEY)
                     + session.finished())

    return order


# Breaches that `embedded-tls` 0.19.0 takes: the connection opens and the data passes, from a server that has proven
# its key all the same (`test_scenario_server_that_sends_no_certificate`).
TAKEN = {"an empty handshake record": "passes over a handshake record with nothing in it",
         "the finished first": "takes a Finished that comes before the certificate",
         "a session ticket": "passes over a session ticket in clear"}


def _passed_over(what: str, doc: dict) -> None:
    if what in TAKEN and doc["error"] is None:
        pytest.xfail(f"embedded-tls 0.19.0 {TAKEN[what]}")


BEFORE = {
    "only zeros": _record_between(lambda s: s.seal_inner(bytes(8))),
    "an empty handshake record": _record_between(lambda s: s.seal(HANDSHAKE, b"")),
    "an empty handshake message": _flight("ee", message(11, b""), "cert", "proof", "fin"),
    "a ticket in the flight": _flight("ee", TICKET, "cert", "proof", "fin"),
    "the certificate twice": _flight("ee", "cert", "cert", "proof", "fin"),
    "extensions after the certificate": _flight("ee", "cert", "ee", "proof", "fin"),
    "the finished first": _flight("ee", "fin", "cert", "proof"),
}


@pytest.mark.parametrize("what", BEFORE)
def test_scenario_unexpected_encrypted_message(clocked, what):
    """Before the handshake is over. An empty record, and a handshake message in an open session, restart the board:
    `test_scenario_unexpected_encrypted_message_that_restarts`."""
    doc = _in_the_flight(clocked, BEFORE[what])
    _passed_over(what, doc)
    assert doc["error"] is not None and doc["received"] == 0, doc


AFTER = {
    "only zeros": lambda s: s.seal_inner(bytes(8)),
    "an empty handshake record": lambda s: s.seal(HANDSHAKE, b""),
}


@pytest.mark.parametrize("what", AFTER)
def test_scenario_unexpected_encrypted_message_after_the_handshake(clocked, what):
    doc = _in_open_session(clocked, AFTER[what])
    _passed_over(what, doc)
    _ended(doc)


def test_scenario_forged_chain(clocked):
    doc = _serve_and_refuse(clocked, fixture("server-forged"), "tls_certificate", "too many signatures")
    assert doc["signatures"] <= 3, doc


def test_scenario_long_private_chain(clocked):
    issuer = clocked["issuer"]
    above = "root-p384"
    for name in ("first", "second", "third"):
        issuer.issue(name, above, authority=True)
        above = name
    issuer.issue("deep-leaf", "third")
    doc = _serve_and_refuse(clocked, issuer.chain("deep-leaf", "third", "second", "first"), "tls_certificate",
                            authority=P384_ROOT)
    assert doc["signatures"] == 0, doc


def test_scenario_long_chain(clocked):
    _serve_and_refuse(clocked, fixture("server-long"), "tls_handshake", "record too large")
    with tls_server(*fixture("server-rsa")) as server:
        _opened(connect(clocked, server.port))


@pytest.mark.parametrize("end,reason", [("cut", "connection cut"), ("notify", "closed by the server")])
def test_scenario_cut_in_the_middle_of_an_answer(clocked, end, reason):
    with tls_server(*fixture("server-rsa"), reply=100, end=end) as server:
        doc = connect(clocked, server.port, read=200)
    assert (doc["error"], doc["reason"], doc["received"]) == ("exchange", reason, 100), doc


def _damaged(u, damage) -> dict:
    """A good handshake and its data as one stream of bytes, changed by `damage`, then the connection closed."""

    def script(session, seen):
        session.flight(RAW_CHAIN, RAW_KEY)
        session.seal(DATA, PAYLOAD[:16])
        session.send(damage(bytes(session.out)))
        session.sock.shutdown(1)

    with raw_server(script) as server:
        return connect(u, server.port, authority=P384_ROOT)


def _flip(at: int):
    return lambda stream: stream[:at] + bytes([stream[at] ^ 0x40]) + stream[at + 1:]


def _after_hello(stream: bytes) -> int:
    return 5 + int.from_bytes(stream[3:5], "big")


def test_scenario_malformed_records(clocked):
    damages = {
        "random from the start": lambda s: os.urandom(300),
        "random after the hello": lambda s: s[:_after_hello(s)] + os.urandom(300),
        "record type": _flip(0),
        "record length": _flip(3),
        "length of 65535": lambda s: s[:3] + b"\xff\xff" + s[5:],
        "message type": _flip(5),
        "cipher suite": _flip(5 + 4 + 2 + 32 + 1 + 32),
        "ciphertext": lambda s: _flip(_after_hello(s) + 40)(s),
        **{f"cut at {at}": (lambda at: lambda s: s[:at])(at) for at in (0, 1, 5, 20)},
        "cut after the hello": lambda s: s[:_after_hello(s)],
        "cut in the flight": lambda s: s[:_after_hello(s) + 600],
        "cut in the data": lambda s: s[:-3],
    }
    outcomes = {}
    for name, damage in damages.items():
        doc = _damaged(clocked, damage)
        outcomes[name] = f"{doc['error']}: {doc['reason']}"
        assert doc["error"] in ("tls_handshake", "tls_certificate", "exchange") and doc["received"] == 0, (name, doc)
    _figures("malformed records", outcomes)


# --- never delays the charger --------------------------------------------------------------------------------------

def test_scenario_silent_server(clocked):
    with Server(silent) as server:
        doc = _refused(connect(clocked, server.port), "timeout", "no handshake in time")
        seen = server.last()
    assert HANDSHAKE_MS <= doc["handshake_ms"] < HANDSHAKE_MS + 1000, doc
    assert seen["data"][:1] == b"\x16" and "closed_after_s" in seen, "the unit kept the connection"
    assert doc["heap_after"] >= doc["heap_before"] - HEAP_NOISE, doc
    _figures("silent server", {"handshake_ms": doc["handshake_ms"], "closed_after_host_s": seen["closed_after_s"]})


# --- bounded cost, and what still works afterwards -----------------------------------------------------------------

def _still_works(u) -> None:
    """MQTT gets a message through and the reader reads a badge."""
    wait_state(u, "connected", 90)
    value = 1000 + stats(u)["uptime_ms"] % 1000
    u["broker"].publish(TOPICS["grid_power_topic"], str(value))
    wait_reading(u, "grid_power", lambda r: r and r.get("value_milli") == value * 1000, timeout_s=30)
    present(u, BADGE_A, KNOWN_LINE)
    reader(u)
    assert FAILED_LINE not in emu_log(u)


def test_scenario_repeated_failures(clocked):
    def copied(session, seen):
        session.flight(RAW_CHAIN, None)

    def cut(session, seen):
        session.flight(RAW_CHAIN, RAW_KEY)
        session.send(bytes(session.out)[:400])
        session.sock.shutdown(1)

    def garbage(session, seen):
        session.server_hello()
        session.clear(DATA, os.urandom(64))

    servers = [
        (tls_server(*fixture("server-expired")), {}),
        (tls_server(*fixture("server-rsa")), {"host": "other.test"}),
        (tls_server(*fixture("server-rsa")), {"authority": P384_ROOT}),
        (tls_server(*fixture("server-rsa"), tls12=True), {}),
        (tls_server(*fixture("server-forged")), {}),
        (tls_server(*fixture("server-long")), {}),
        (raw_server(copied), {"authority": P384_ROOT}),
        (raw_server(cut), {"authority": P384_ROOT}),
        (raw_server(garbage), {"authority": P384_ROOT}),
    ]
    try:
        with tls_server(*fixture("server-rsa")) as good:
            time.sleep(2)  # the buffers of the request before are freed a moment after its answer
            first = _opened(connect(clocked, good.port))["heap_before"]
        errors: dict[str, int] = {}
        with Server(silent) as mute:
            for n in range(50):
                server, kw = (mute, {}) if n % 25 == 24 else servers[n % len(servers)]
                doc = connect(clocked, server.port, **kw)
                assert doc["error"] is not None and doc["sent"] == 0, (n, doc)
                errors[f"{doc['error']}: {doc['reason']}"] = errors.get(f"{doc['error']}: {doc['reason']}", 0) + 1
        with tls_server(*fixture("server-rsa")) as good:
            time.sleep(2)
            last = _opened(connect(clocked, good.port))["heap_before"]
    finally:
        for server, _ in servers:
            server.close()
    _figures("50 failures", {"errors": errors, "heap_free_before": first, "heap_free_after": last})
    assert len(errors) >= 7, errors
    assert last >= first - HEAP_NOISE, (first, last)
    _still_works(clocked)


def test_scenario_low_heap(clocked):
    """`/debug/heap-leave` holds heap so that opening would leave less than the HTTP floor free. With MQTT switched
    off: the session's memory, given back for the connection, would be more than what has to be missing."""
    u = clocked
    wait_state(u, "connected", 90)
    put(u, settings(u["broker"], enabled=False))
    with tls_server(*fixture("server-rsa")) as server:
        time.sleep(2)
        status, held = api(u, "POST", "/debug/heap-leave", {"bytes": 40_000, "ms": 30_000})
        assert status == 200, (status, held)
        doc = connect(u, server.port)
        wait_until(lambda: api(u, "POST", "/debug/heap-leave", {"bytes": 0})[0] == 200, timeout_s=40,
                   what="the heap released")
        _refused(doc, "no_memory", "no memory")
        assert doc["heap_after"] >= doc["heap_before"] - HEAP_NOISE, doc
        _figures("low heap", {"held": held, "refused": doc})
        _opened(connect(u, server.port))
    put(u, settings(u["broker"]))
    _still_works(u)


# --- the badge reader ----------------------------------------------------------------------------------------------

def test_scenario_encrypted_connections_with_a_working_reader(clocked):
    with tls_server(*fixture("server-p256")) as server:
        for n in range(50):
            _opened(connect(clocked, server.port, authority=P384_ROOT))
    _still_works(clocked)


def test_scenario_encrypted_connection_with_a_reader_stuck_in_a_transfer(clocked):
    reader(clocked, mode="stalled")
    try:
        with tls_server(*fixture("server-p384")) as server:
            doc = _opened(connect(clocked, server.port, authority=P384_ROOT))
    finally:
        reader(clocked)
    _figures("reader stuck", {"handshake_ms": doc["handshake_ms"]})
    _still_works(clocked)


# --- what restarts the Wi-Fi board today ---------------------------------------------------------------------------

@pytest.fixture(scope="module")
def doomed():
    """A unit of its own for the connections that restart it."""
    with _unit("restarts") as u:
        u["route_timeout"] = 25  # a unit that restarts answers nothing
        yield u


def _no_restart(u, run) -> None:
    wait_until(lambda: try_state(u), timeout_s=120, what="the unit back")
    u.pop("clock", None)
    _clock(u)
    before = boots(emu_log(u))
    try:
        doc = run(u)
    except (OSError, http.client.HTTPException):
        doc = None
    time.sleep(3)  # for the boot line of a unit that restarted
    if boots(emu_log(u)) > before:
        pytest.xfail("the unit restarted: embedded-tls 0.19.0 panics (design m6-tls-client D1, issue #243)")
    _ended(doc)


def test_scenario_record_in_clear_that_restarts(doomed):
    """A handshake message that is no session ticket."""
    _no_restart(doomed, lambda u: _in_open_session(u, lambda s: s.clear(HANDSHAKE, message(8, b"\x00\x00"))))


@pytest.mark.parametrize("what", ["an empty record", "a handshake message in an open session"])
def test_scenario_unexpected_encrypted_message_that_restarts(doomed, what):
    put_in = {"an empty record": lambda s: s.seal_inner(b""),
              "a handshake message in an open session": lambda s: s.seal(HANDSHAKE, message(8, b"\x00\x00"))}[what]
    _no_restart(doomed, lambda u: _in_open_session(u, put_in))


# --- a network esp-emu's user mode cannot give ---------------------------------------------------------------------

@pytest.fixture(scope="module")
def netns() -> dict:
    """One run of `tls_netns.py` for the two tests below, its figures."""
    if os.environ.get("NOVA_L2_TLS_STALL") != "1":
        pytest.skip("NOVA_L2_TLS_STALL not set: needs unprivileged user namespaces and nft, which CI's runners refuse")
    image = _image()
    workdir = _artifacts() / "netns"
    shutil.rmtree(workdir, ignore_errors=True)
    workdir.mkdir(parents=True)
    if subprocess.run(["unshare", "-Urn", "true"], capture_output=True).returncode != 0:
        pytest_missing("unprivileged user namespaces are refused here")
    nvs = nova_nvs_image(workdir, "netns", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", GATEWAY,
                                            "--rfid", "required"])
    flash = copy_with_nvs(image, workdir, "netns", nvs)
    out = workdir / "netns.json"
    run = subprocess.run(["unshare", "-Urn", sys.executable, str(Path(__file__).parent / "tls_netns.py"), str(flash),
                          str(workdir), str(out)], capture_output=True, text=True, timeout=600)
    assert run.returncode == 0, run.stdout[-4000:] + run.stderr[-4000:]
    return json.loads(out.read_text())


def test_scenario_server_that_stops_acknowledging(netns):
    """Task 3.1: no ACK after the TCP connection. The handshake ends after 15 s; meanwhile an Off is stored and the
    reader reads a badge."""
    seen = netns["stall"]
    _figures("no acknowledgement", seen)
    doc = seen["answer"]
    _refused(doc, "timeout", "no handshake in time")
    assert HANDSHAKE_MS <= doc["handshake_ms"] < HANDSHAKE_MS + 1000, doc
    assert seen["off_stored_ms"] is not None and seen["off_stored_ms"] <= 2000, seen
    assert seen["badge_read_while_waiting"] and seen["off_stored_while_waiting"], seen
    assert doc["heap_after"] >= doc["heap_before"] - HEAP_NOISE, doc
    assert not netns["restarted"]


def test_scenario_network_lost_during_the_handshake(netns):
    """Packets stop in both directions while the handshake waits (the link of the host's side goes down): the unit
    keeps its association, which esp-emu cannot end."""
    seen = netns["lost"]
    _figures("network lost", seen)
    assert seen["ended_ms_after_the_request"] is not None, seen
    assert HANDSHAKE_MS <= seen["ended_ms_after_the_request"] < HANDSHAKE_MS + 1500, seen
    assert seen["heap_free_after"] >= seen["heap_free_before"] - HEAP_NOISE, seen
    _opened(seen["next"])
    assert not netns["restarted"]
