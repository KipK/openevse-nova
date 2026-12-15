"""L2: the event stream `/api/v1/events` of firmware/esp32 (change m1-firmware-integration, task 5.8, design D6, D12;
m1-api-v1 spec `local-api` "Event stream starts with a snapshot", "Bounded clients"; spec `http-server` "Slow peers
are cut off": "WebSocket client that never reads", "Commands always find a connection": "WebSocket clients over the
access point and a pause"; the task 5.1 review constraint on the write deadline).

Same setting as test_http.py: the `test` image booted in esp-emu alone (no relay, no simulator), the host reaching
the guest's port 80 through `hostfwd`, a small standard-library WebSocket client (`ws_client.py`). The stalled-core
scenario needs a charger whose status is known, so it runs on the relay and simulator chain of
test_smoke_chain.py in `test_events_chain.py`.

Making Nova's frames block at L2: esp-emu's user-mode network terminates the guest's TCP connection itself and
buffers what the host side has not read, megabytes of it (measured: 1.2 MB read back after 20 s with a 4 KB host
receive buffer), so a client that only stops reading never blocks the guest's writes in a test's time. The two
write-deadline tests therefore make Nova write fast: they send pings back to back (125 B each, every one answered
with a pong), which fills those buffers within seconds, then Nova's next message cannot be written and its 2 s
deadline (`http_socket.rs`) cuts the connection. Durations are read from the guest's own log (its clock runs
slower than the host's while the emulator is this busy). What this does not show: a real phone or browser
socket, a real radio's timing (L3).

Switched on by NOVA_L2_HTTP=1 (ci-run.sh sets it for `nova` images), esp32s3 only. Logs in `artifacts/events/`.
"""
import json
import os
import re
import shutil
import socket
import struct
import time
from pathlib import Path

import pytest

import nvs_support as nv
from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import (AP_ADDRESS, DEFAULT_AP_PSK, STATION, Emu, _held_connection, _info_ok, http_request,
                       http_request_retry, wait_until)
from ws_client import OP_CLOSE, OP_TEXT, Closed, HandshakeRefused, WsClient

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

MAX_CLIENTS = 4  # api::ws::MAX_CLIENTS (m1-web-ui D19)
MAX_AP_CLIENTS = 1  # api::ws::MAX_AP_CLIENTS
# api::write_bound: FIRST_CHUNK_BOUND_MS for a message's first kilobyte, CHUNK_BOUND_MS for each further one.
WRITE_BOUNDS_MS = (2000, 4000)
# What the guest's executor may add to the deadline before the timer fires and the line is logged.
DEADLINE_SLACK_MS = 150
# `armed at A ms for B ms`: the message's first write and 2 s, or its last full kilobyte and 4 s (`http_socket.rs`);
# every message of these tests is flushed on its own and under 2 KB, so A is the message's first write (a pong, 2 s)
# or a re-arm within ms of it (a state message over 1 KB, 4 s).
MISSED = re.compile(r"^\s*(\d+) WARN .*write deadline missed \(armed at (\d+) ms for (\d+) ms, "
                    r"response started at (\d+) ms\)", re.M)
# A message's one re-arm comes within this of its first write (the 1 KB goes into the empty transmit buffer).
REARM_WITHIN_MS = 100
# A 125 B ping, masked with a zero key (any key is valid; Nova answers with the same 125 B).
PING_FRAME = struct.pack("!BB", 0x89, 0x80 | 125) + b"\0\0\0\0" + b"p" * 125


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def image() -> Path:
    path = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not path.is_file():
        _missing(f"firmware image not found: {path} (set NOVA_L2_IMAGE)")
    if shutil.which("esp-emu") is None:
        _missing("esp-emu not on PATH")
    if shutil.which("cargo") is None:
        _missing("cargo not on PATH (needed to run tools/nova-nvs)")
    return path


@pytest.fixture(scope="module")
def chip(image: Path) -> str:
    chip = os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    return chip


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "events"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def stats(port: int, host: str = STATION) -> dict:
    status, _, doc = http_request_retry(port, "GET", "/debug/stats", host=host)
    assert status == 200, (status, doc)
    return doc


@pytest.fixture(scope="module")
def unit(image, chip, workdir):
    """A unit on esp-emu's network (the `l2` fixture), answering HTTP, with its first snapshot published."""
    nvs = nova_nvs_image(workdir, "station", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", ""])
    flash = copy_with_nvs(image, workdir, "station", nvs)
    emu = Emu(chip, flash, workdir / "station.log", timeout_s=600)
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=90, what="HTTP on the station address")
        wait_until(lambda: http_request(emu.port, "GET", "/api/v1/state")[0] == 200, timeout_s=30,
                   what="the first state snapshot")
        yield emu
    finally:
        time.sleep(2)  # let esp-emu write the last log lines before it is killed
        emu.stop()


@pytest.fixture
def no_clients(unit):
    """Every test starts and ends with no WebSocket client (a failed test must not leave a slot taken)."""
    wait_until(lambda: stats(unit.port)["ws"]["clients"] == 0, timeout_s=15, what="no WebSocket client")
    yield
    wait_until(lambda: stats(unit.port)["ws"]["clients"] == 0, timeout_s=15, what="every slot freed")


def connect(port: int, **kwargs) -> WsClient:
    """`WsClient.connect`, retried while hostfwd's connection finds no listening task (design D12)."""
    host = kwargs.pop("host", STATION)
    deadline = time.monotonic() + 10
    while True:
        try:
            return WsClient.connect(port, host=host, **kwargs)
        except (ConnectionError, Closed):
            if time.monotonic() > deadline:
                raise
            time.sleep(0.5)


def missed_deadlines(emu: Emu) -> list[tuple[int, int, int, int]]:
    """(logged at, armed at, bound, message started at), guest ms, of every write that missed its deadline so far."""
    return [(int(at), int(armed), int(bound), int(started))
            for at, armed, bound, started in MISSED.findall(emu.log.read_text(errors="replace"))]


def flood_pings(client: WsClient, *, until_s: float, drip: int = 0, drip_every_s: float = 0.25):
    """Send pings back to back without ever cutting a frame (non-blocking sends of whole frames, the unsent tail
    first) and, with `drip`, read that many bytes every `drip_every_s`. Returns (how it ended, bytes read, longest
    gap in seconds between two sends that went out)."""
    sock = client.sock
    sock.setblocking(False)
    batch = PING_FRAME * 40
    pending = b""
    read = 0
    next_drip = time.monotonic()
    last_send = time.monotonic()
    longest_gap = 0.0
    deadline = time.monotonic() + until_s
    try:
        while time.monotonic() < deadline:
            if not pending:
                pending = batch
            try:
                sent = sock.send(pending)
                pending = pending[sent:]
                now = time.monotonic()
                longest_gap = max(longest_gap, now - last_send)
                last_send = now
            except BlockingIOError:
                time.sleep(0.005)
            if drip and time.monotonic() >= next_drip:
                next_drip += drip_every_s
                try:
                    chunk = sock.recv(drip)
                    if not chunk:
                        return "eof", read, longest_gap
                    read += len(chunk)
                except BlockingIOError:
                    pass
    except (ConnectionResetError, BrokenPipeError) as e:
        return type(e).__name__, read, longest_gap
    return "still open", read, longest_gap


def _assert_cut_by_the_write_deadline(emu: Emu, before: int) -> int:
    """A new `write deadline missed` line, logged within its bound plus slack of the time the deadline was armed.
    Returns the bound (ms)."""
    lines = wait_until(lambda: missed_deadlines(emu)[before:], timeout_s=10, what="the write-deadline log line",
                       step_s=0.5)
    at, armed, bound, started = lines[0]
    assert bound in WRITE_BOUNDS_MS, lines
    assert bound <= at - armed <= bound + DEADLINE_SLACK_MS, lines
    if bound == WRITE_BOUNDS_MS[0]:
        # Never re-armed: one 2 s bound from the message's first write.
        assert armed == started and at - started <= bound + DEADLINE_SLACK_MS, lines
    else:
        # Re-armed once, by the first kilobyte, within ms of the message's first write.
        assert 0 <= armed - started < REARM_WITHIN_MS, lines
    return bound


# --- the stream -----------------------------------------------------------------------------------------------

def test_scenario_client_connects(unit, no_clients):
    """m1-api-v1 "Client connects": the first message is {"type": "state"} with a seq equal to the last event
    sequence number it includes (the state's own `seq`), not a resync; the session answers a ping; a second
    connection starts again with a complete state (as after a restart: there is no per-client memory)."""
    for _ in range(2):
        c = connect(unit.port)
        try:
            first = c.recv_json(timeout=10)
            assert first["type"] == "state" and first["resync"] is False, first
            assert first["seq"] == first["state"]["seq"] >= 1, first
            assert first["state"]["status"]["kind"] == "unknown", first  # no controller on this unit
            c.ping(b"hello")
        finally:
            c.send(OP_CLOSE, struct.pack("!H", 1000))
            c.close()


def test_scenario_events_route_refusals(unit, no_clients):
    """`/api/v1/events` without an upgrade is 426 `upgrade_required`; an upgrade under a foreign Host or Origin is
    403 `origin_rejected` before any 101 and takes no slot (m1-api-v1 "Allowed host names", guard on the upgrade)."""
    status, _, doc = http_request(unit.port, "GET", "/api/v1/events")
    assert (status, doc["error"]["code"]) == (426, "upgrade_required"), (status, doc)
    for kwargs in (dict(host="evil.example"), dict(origin="http://evil.example")):
        with pytest.raises(HandshakeRefused) as refused:
            connect(unit.port, **kwargs)
        assert (refused.value.status, refused.value.body["error"]["code"]) == (403, "origin_rejected"), kwargs
    assert stats(unit.port)["ws"]["clients"] == 0


def test_scenario_fifth_client(unit, no_clients, workdir):
    """m1-api-v1 "Fifth client" (m1-web-ui D19): with 4 clients connected a fifth upgrade gets 503 `too_many_clients`
    and the four others are unaffected (each still answers a ping, none was closed). Once one leaves, a new client is
    admitted. Also records the free heap with 0, 1 and 4 clients (design D14; `artifacts/events/heap.json`)."""
    port = unit.port
    # A connection that just closed keeps its 2 KB request buffer while picoserve shuts it down (up to the 5 s
    # read timeout): wait for those to go before the idle figure.
    time.sleep(6)
    idle = stats(port)["heap"]
    clients = [connect(port)]
    try:
        assert clients[0].recv_json()["type"] == "state"
        time.sleep(6)
        with_one = stats(port)["heap"]
        clients += [connect(port) for _ in range(MAX_CLIENTS - 1)]
        for c in clients[1:]:
            assert c.recv_json()["type"] == "state"
        time.sleep(6)
        with_all = stats(port)
        assert with_all["ws"]["clients"] == MAX_CLIENTS, with_all
        with pytest.raises(HandshakeRefused) as refused:
            WsClient.connect(port, host=STATION)
        assert (refused.value.status, refused.value.body["error"]["code"]) == (503, "too_many_clients")
        for c in clients:
            c.ping()
        assert stats(port)["ws"]["clients"] == MAX_CLIENTS
        figures = {"free_idle": idle["free"], "free_one_client": with_one["free"],
                   "free_all_clients": with_all["heap"]["free"],
                   "per_client": (idle["free"] - with_all["heap"]["free"]) // MAX_CLIENTS,
                   "min_free": with_all["heap"]["min_free"],
                   # Core-0 (executor) stack high-water since boot, with 4 streams polled twice a second.
                   "main_stack_used": with_all["stack"]["main_used"],
                   "main_stack_total": with_all["stack"]["main_total"]}
        (workdir / "heap.json").write_text(json.dumps(figures, indent=2))
        print("heap with the event stream:", figures)
        # Room for a transient frame of the render paths (the state context, the info document).
        assert figures["main_stack_total"] - figures["main_stack_used"] >= 4096, figures

        clients.pop().close()
        wait_until(lambda: stats(port)["ws"]["clients"] == MAX_CLIENTS - 1, timeout_s=10, what="a slot freed")
        clients.append(connect(port))
        assert clients[-1].recv_json()["type"] == "state"
    finally:
        for c in clients:
            c.close()


def _closed_by_guest(sock: socket.socket, limit_s: float) -> float:
    """The host's monotonic time at which the guest closed `sock` (EOF or reset), polled every 0.1 s."""
    sock.setblocking(False)
    deadline = time.monotonic() + limit_s
    while time.monotonic() < deadline:
        try:
            if sock.recv(1) == b"":
                return time.monotonic()
        except BlockingIOError:
            pass
        except OSError:
            return time.monotonic()
        time.sleep(0.1)
    raise AssertionError(f"still open after {limit_s} s")


def test_scenario_four_websocket_clients_and_a_pause(unit, no_clients):
    """Spec `http-server` "Four WebSocket clients and a pause" (task 5.10, m1-web-ui D19): with 4 WebSocket clients
    connected and 2 more connections held by slow clients, a pause from a third HTTP client is answered 200 while all
    six are still open, on the 7th and last station connection. The WebSocket sessions are unaffected (each still answers a ping).
    Each held connection is answered one keep-alive request before the pause is sent, so a guest task holds it
    (esp-emu's forwarder accepts a host connection before the guest does, and may forward its SYN 1 s or 3 s late:
    a connection merely opened might not reach the guest until after the pause, safety review 2 of 5.10), then sent
    the start of a second request, which keeps that task until the 5 s request read timeout: the guest closes each
    4.5 to 6.5 s after those bytes (the margin of the slowloris test, test_http.py), after the pause was answered."""
    port = unit.port
    time.sleep(6)  # earlier connections are closed and their tasks listen again
    clients = []
    idle = []
    try:
        for _ in range(MAX_CLIENTS):
            clients.append(connect(port))
            assert clients[-1].recv_json()["type"] == "state"
        held_at = []
        for _ in range(2):
            idle.append(_held_connection(port))
            held_at.append(time.monotonic())
        status, _, doc = http_request_retry(port, "POST", "/api/v1/commands/pause",
                                            headers={"Content-Type": "application/json"}, body=b"{}")
        answered_at = time.monotonic()
        assert status == 200, (status, doc)
        answered = answered_at - held_at[0]
        assert answered < 4.5, f"answered {answered:.1f} s after the first connection was held: it may be cut"
        for s in idle:
            with pytest.raises(BlockingIOError):  # open: no EOF, no reset
                s.recv(1)
        for c in clients:
            c.ping()
        closed_at = [_closed_by_guest(s, 10) for s in idle]
        lifetimes = [round(c - t, 1) for c, t in zip(closed_at, held_at)]
        print(f"held connections closed after {lifetimes} s")
        assert all(4.5 <= t <= 6.5 for t in lifetimes), lifetimes
        assert answered_at < min(closed_at), "a held connection was closed before the pause was answered"
        assert stats(port)["ws"]["clients"] == MAX_CLIENTS
    finally:
        for s in idle:
            s.close()
        for c in clients:
            c.close()


def test_scenario_client_frame_over_125_bytes_closes_1009(unit, no_clients):
    """m1-api-v1 "Bounded clients": a text frame of 125 B is ignored (the session still answers a ping), one of
    126 B closes the connection with 1009."""
    c = connect(unit.port)
    try:
        assert c.recv_json()["type"] == "state"
        c.send(OP_TEXT, b"x" * 125)
        c.ping()
        c.send(OP_TEXT, b"x" * 126)
        with pytest.raises(Closed) as closed:
            while True:
                c.recv_json(timeout=10)
        assert (closed.value.how, closed.value.code) == ("close", 1009), closed.value
    finally:
        c.close()


# --- write deadline -------------------------------------------------------------------------------------------

def test_scenario_websocket_client_that_never_reads(unit, no_clients):
    """spec `http-server` "WebSocket client that never reads": a client that never reads its socket (4 KB receive
    buffer, not one byte read, not even the first state) and makes Nova write (pings back to back, module doc).
    Its session is closed within 2 s of the first blocked frame, 4 s if the blocked message is over 1 KB and its
    first kilobyte went out: the guest logs the miss 2000 ms after that message's first write, or 4000 ms after
    its first kilobyte (plus executor slack); the connection is reset and its client slot is freed (a new client
    is admitted and served)."""
    before = len(missed_deadlines(unit))
    c = connect(unit.port, rcvbuf=2048)
    try:
        ended, _, _ = flood_pings(c, until_s=120)
    finally:
        c.close()
    _assert_cut_by_the_write_deadline(unit, before)
    assert ended in ("ConnectionResetError", "BrokenPipeError"), ended
    wait_until(lambda: stats(unit.port)["ws"]["clients"] == 0, timeout_s=10, what="the slot freed")
    after = connect(unit.port)
    try:
        assert after.recv_json()["type"] == "state"
    finally:
        after.close()


def test_scenario_slow_reader_that_sends_frames_is_still_cut(unit, no_clients):
    """Task 5.1 review (design D12): the write deadline is cleared only by a flush that ends a message, never by a
    read, so a peer that keeps sending frames (here back to back, so more often than the bound) while it drips its
    window open (32 B every 250 ms) cannot keep a message unfinished for longer than its bound (2 s, or 4 s after
    the first kilobyte of a message over 1 KB): the session is cut by the write deadline like a reader that never
    reads, after it read part of what Nova sent."""
    before = len(missed_deadlines(unit))
    c = connect(unit.port, rcvbuf=2048)
    try:
        ended, read, longest_gap = flood_pings(c, until_s=150, drip=32)
    finally:
        c.close()
    bound = _assert_cut_by_the_write_deadline(unit, before)
    assert ended in ("ConnectionResetError", "BrokenPipeError", "eof"), ended
    assert read > 0, "the client read nothing: this is the never-reads case"
    assert longest_gap < bound / 1000, f"the client went {longest_gap:.1f} s without sending"
    wait_until(lambda: stats(unit.port)["ws"]["clients"] == 0, timeout_s=10, what="the slot freed")


# --- the access point -----------------------------------------------------------------------------------------

def test_scenario_websocket_clients_over_the_access_point_and_a_pause(image, chip, workdir):
    """spec `http-server` "Commands always find a connection", over the access point (task 5.8 safety review): it
    has 3 connections, so a unit with no stored network (access point only, esp-emu's station joined it with the
    default password) admits 1 WebSocket client through it; a second upgrade gets 503 `too_many_clients` before any
    101, a pause over the access point is answered while the first session is open, and so are 10 short requests 0.3 s apart in a
    row, each on its own connection and without a retry (`m1-web-ui` task 3.8: with 2 connections a socket that had
    just closed was not listening again in time, and L3 saw most of them refused). Also records the free heap
    with 1 access point client and 1 WebSocket client (design D14, `artifacts/events/heap-ap.json`)."""
    flash = copy_with_nvs(image, workdir, "ap", b"\xFF" * nv.nvs_row()[1])
    emu = Emu(chip, flash, workdir / "ap.log", ap_password=DEFAULT_AP_PSK, timeout_s=300)
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        wait_until(lambda: http_request_retry(emu.port, "GET", "/api/v1/state", host=AP_ADDRESS)[0] == 200,
                   timeout_s=30, what="the first state snapshot")
        time.sleep(6)  # the connections above give their request buffers back (test_scenario_fifth_client)
        idle = stats(emu.port, AP_ADDRESS)["heap"]
        first = connect(emu.port, host=AP_ADDRESS)
        try:
            assert first.recv_json()["type"] == "state"
            time.sleep(6)
            with_one = stats(emu.port, AP_ADDRESS)
            assert with_one["ws"]["clients"] == MAX_AP_CLIENTS, with_one
            with pytest.raises(HandshakeRefused) as refused:
                connect(emu.port, host=AP_ADDRESS)
            assert (refused.value.status, refused.value.body["error"]["code"]) == (503, "too_many_clients")

            status, _, doc = http_request_retry(emu.port, "POST", "/api/v1/commands/pause", host=AP_ADDRESS,
                                                headers={"Content-Type": "application/json"}, body=b"{}")
            assert status == 200, (status, doc)
            first.ping()
            assert stats(emu.port, AP_ADDRESS)["ws"]["clients"] == MAX_AP_CLIENTS
            answered = []
            for _ in range(10):
                try:
                    answered.append(http_request(emu.port, "GET", "/api/v1/info", host=AP_ADDRESS)[0])
                except OSError as e:
                    answered.append(type(e).__name__)
                # 0.3 s apart: under esp-emu a closed connection takes longer to listen again than on silicon, so
                # back to back even 3 connections refuse; with 2 (before task 3.8) this still fails at once.
                time.sleep(0.3)
            assert answered == [200] * 10, answered
            first.ping()
            figures = {"free_idle": idle["free"], "free_one_client": with_one["heap"]["free"],
                       "min_free": with_one["heap"]["min_free"]}
            (workdir / "heap-ap.json").write_text(json.dumps(figures, indent=2))
            print("heap over the access point, 1 AP client + 1 WebSocket client:", figures)
        finally:
            first.close()
    finally:
        time.sleep(2)
        emu.stop()
