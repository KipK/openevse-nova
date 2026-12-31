"""L2: heap with up to four long-lived slots (change `m1-web-ui`, task 3.6, design D19): the free heap and its low-water
mark (`/debug/stats`) idle and with 1, 2, 3 and 4 open event streams, each figure 6 s after the last change; then
with 4 streams and an installer upload (refused 503 `too_many_clients`, the slot count is the long-lived total), then
with 3 streams and an upload (refused 503 `busy`: the free heap, about 59.2 kB, is under the 63,040 B an upload needs,
work block 5,544 + reserve 57,496; the streams stay up; since `m6-ap-memory` the station's access point services hold
nothing and the rest of the heap is held for this row and the 3-stream held rows), then with 2 streams and an upload running (one slot each): the requirement (owner 2026-12-19, an upload is admitted
beside 2 streams on a station unit: HA and the client doing the update), asserted: accepted, running, floor held.
Since `m1-setup-network` D8 (the access point's boxed socket set and DNS state) plus 352 B of later changes every row is
6,556 B under the figures of `m1-web-ui` D19, which this supersedes: see `m2-phases-energy-meter` design A16 for the
table and the cause split. The access point admits 1 long-lived client (`MAX_AP_CLIENTS`), so there the same ladder is
0 and 1 stream, and an upload with the stream open (refused `too_many_clients`) and alone (running).

Two units on esp-emu, L2 evidence only (emulated Wi-Fi and cores; the classic chip's heap is L3, task 10.5):
- station only: the `l2` fixture, reached on the station address;
- AP + 1 AP client: no stored SSID, so the access point is up and esp-emu's station joined it with the default
  password; reached on the access point's address.

Every refusal must be a 503 with a JSON error body, never a reset, a timeout or a panic: the unit still answers
`/debug/stats` afterwards and its log holds no panic. The figures go to `artifacts/stream-heap/heap-<layout>.json`
and are copied into the design by hand (m2-phases-energy-meter A16).

The upload is the unit's own `test` image, cut after 100,000 B with its full `Content-Length`: the update is
accepted, writes the inactive slot, and ends 400 `invalid_body` after the 10 s stall; `otadata` is never switched.
Switched on by NOVA_L2_HTTP=1, esp32s3 only.

Since `m2-ota-not-while-charging` (tasks 6.7, design D7, D9, R7) the station ladder above runs on a unit with no
controller, so the link is down, no hold can be proven and the full reserve applies: its rows stay as they were. The
held rows run on the chain (`test_reset.chain_unit`: the simulator behind nova-rapi-relay `--augment`, no vehicle
connected, so the hold is proven):
- 2 streams + a held upload: accepted, `min_free` at or above 32,768 B;
- 3 streams + a held upload, no other request in flight: accepted (the free heap sits between the held need of 50,752 B
  and the full need of 63,040 B); with other traffic a 503 `busy` is allowed, not promised (probe 0.2);
- 3 streams + an upload with the link cut: 503 `busy`, the streams kept, no reset;
and the R7 comparison (design R7 decision rule): 2 streams + an upload + 4 extra sequential requests during a
collecting store, 12 runs on `main` at 0b89ac66 and 12 on this change, the lowest `min_free` and the number of runs under
32,768 B of each, then the rule. A one-off comparison made at merge time, not a regression test (owner decision
2026-12-20): about 35 minutes of host time for the 48 runs, and an image of `main` that CI has no business building. Manual
only, like the soaks: it needs `NOVA_L2_R7_MAIN=1` (never set by `ci-run.sh` or a workflow, `check-no-soak.sh` fails CI
if one does) and the image of `ci-run.sh nova baseline`; it skips otherwise. The 12-run loops on this change are part
of it (they are half of the comparison; the single-run rows above and below stay in the suite).

With MQTT (change `m2-mqtt-client` task 6.5, design D2, D5, R8; NOVA_L2_MQTT=1): a station unit whose `nvs` holds an
enabled MQTT record for a Mosquitto broker on the host (`mqtt_support.Broker`), with commands accepted and Home Assistant
announced (`m3-mqtt-discovery` 6.2) and four vehicle topics of 52 bytes (`m3-vehicle-data` 4.2), `heap-station-mqtt.json`. Rows with
MQTT connected (idle, 1 and 2 streams), then "Upload beside two streams and MQTT": the upload is admitted (the
session yields, the status reads `yielded` while it runs), row "2 streams, MQTT yielded, upload running"; the stall
ends it and MQTT connects again. Then MQTT disabled by a PUT: rows idle and 2 streams with MQTT off and "Upload with
MQTT disabled" (admitted, the status stays `disabled`: no yield), row "2 streams, MQTT off, upload running". R8: the
two upload rows are within 256 B of each other (nothing of the session is left on the heap once it yielded). Each
upload is sent at least `SETTLE_S` after the last `/debug/stats` read (the method note of task 6.5: a connection that
just closed still holds its buffers). Last, the main stack's high-water mark is at most 24,576 B (final safety review
S1).
"""
import base64
import json
import os
import re
import socket
import time
from pathlib import Path

import pytest

from mqtt_support import STACK_BOUND, Broker, get, main_stack_high_water, nvs_args, put, settings, wait_state
from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_ota import _image_len
from test_http import AP_ADDRESS, DEFAULT_AP_PSK, STATION, Emu, _info_ok, chip, http_request_retry, image, wait_until  # noqa: F401
from ws_client import Closed, HandshakeRefused, WsClient

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

ROUTE = "/api/v1/installer/firmware"
JSON = {"Content-Type": "application/json"}
SETTLE_S = 6
MIN_FREE_FLOOR = 32768  # the free heap's low-water mark must stay above this on every row (D19, `CACHE_HOT_RESERVE`)
# Streams open at which the upload of the station's ladder meets a short heap and is refused 503 `busy`. Since
# `m6-ap-memory` the access point's services hold nothing while it is off, so 3 streams no longer bring the free heap
# under the upload's need by themselves: the rest is held (`/debug/heap-leave`).
BUSY_AT_STATION = 3
# What is left free for the rows with 3 streams: under the full need (63,040 B) and over the held need (50,752 B).
THREE_STREAMS_LEFT = 60_000
UPLOAD_BYTES = 100_000
OTA_0 = 0x10000  # the first app slot of partitions/min_spiffs.csv in a merged image
PANIC = re.compile(r"panicked at|PANIC|Guru Meditation|abort\(\)")
# R8 (m2-mqtt-client design): the free heap of an upload beside 2 streams, MQTT yielded against MQTT off.
R8_BOUND = 256


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "stream-heap"
    base.mkdir(parents=True, exist_ok=True)
    for old in base.iterdir():
        if old.is_file():
            old.unlink()
    return base


def _stats(port: int, host: str) -> dict:
    status, _, doc = http_request_retry(port, "GET", "/debug/stats", host=host)
    assert status == 200, (status, doc)
    return doc


def _heap(port: int, host: str, clients: int, running: socket.socket | None = None) -> dict:
    """Free heap and low-water, read `SETTLE_S` after the last change (connections that just closed hold their request
    buffer for a while, test_events.py `test_scenario_fifth_client`). `ws.clients` counts the long-lived slots in use
    (open streams and a running upload, D19), measured here, never assumed. The row is refused when the unit counts
    another number than `clients` (the figure would belong to another row), when `min_free` is under
    `MIN_FREE_FLOOR`, or, given the socket of a running upload, when the unit has answered it by the time the figures
    were read (the upload ended: they would be the idle figures, not the upload's). The stats read is bounded by
    `http_request_retry`."""
    time.sleep(SETTLE_S)
    doc = _stats(port, host)
    row = {"free": doc["heap"]["free"], "min_free": doc["heap"]["min_free"], "long_lived": doc["ws"]["clients"]}
    assert row["long_lived"] == clients, f"{clients} long-lived clients expected, the unit counts {row['long_lived']}: {row}"
    assert row["min_free"] >= MIN_FREE_FLOOR, f"min_free under {MIN_FREE_FLOOR} B: {row}"
    if running is not None:
        late = _answer(running, 0.3)
        assert late is None, f"the upload ended before its figures were read: {late[:120]!r}"
    return row


def _connect(port: int, host: str) -> WsClient:
    """A stream, retried for 10 s while the unit's connection tasks are busy: a connection that was opened and then
    closed or refused is closed here, so a retry never leaves a slot held by a client that no one reads."""
    deadline = time.monotonic() + 10
    while True:
        client = None
        try:
            client = WsClient.connect(port, host=host)
            assert client.recv_json(timeout=10)["type"] == "state"
            return client
        except (ConnectionError, Closed, HandshakeRefused):
            if client is not None:
                client.close()
            assert time.monotonic() < deadline, "no WebSocket connection"
            time.sleep(0.5)


def _refused_upgrade(port: int, host: str) -> HandshakeRefused:
    """The refusal of an upgrade past the limit, retried while hostfwd's connection finds no free connection task (the
    access point has 2 of them: one is the open stream, the other may still hold the request before)."""
    deadline = time.monotonic() + 15
    while True:
        try:
            WsClient.connect(port, host=host)
            pytest.fail("an upgrade past the limit was accepted")
        except HandshakeRefused as refused:
            return refused
        except (ConnectionError, Closed):
            assert time.monotonic() < deadline, "no answer to an upgrade past the limit"
            time.sleep(0.5)


def _login(port: int, host: str) -> str:
    status, _, doc = http_request_retry(port, "POST", "/api/v1/auth/login", host=host, headers=JSON,
                                        body=json.dumps({"pin": TEST_PIN}).encode(), timeout=60)
    assert status == 200, (status, doc)
    return doc["token"]


def _upload(port: int, host: str, token: str, body: bytes) -> socket.socket:
    """An upload that declares the whole image; the body follows with `send_body`, after the unit had its say on the
    headers (a refusal closes the connection with the body unread, and the reset would discard its answer)."""
    sock = socket.create_connection(("127.0.0.1", port), timeout=60)
    pin = base64.b64encode(TEST_PIN.encode()).decode()
    head = (f"POST {ROUTE} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Bearer {token}\r\nNova-Installer-Pin: {pin}\r\n"
            f"Content-Type: application/octet-stream\r\nContent-Length: {len(body)}\r\n\r\n")
    sock.sendall(head.encode())
    return sock


def _send_body(sock: socket.socket, body: bytes) -> None:
    sock.sendall(body[:UPLOAD_BYTES])


def _app_image(merged: Path) -> bytes:
    """The unit's own app image out of the merged one: a valid image to start an update with."""
    raw = merged.read_bytes()[OTA_0:]
    return raw[:_image_len(raw)]


def _answer(sock: socket.socket, timeout_s: float) -> bytes | None:
    """What the unit answered, whole (the headers, then `Content-Length` bytes of body; the end of the connection also
    ends it), or None when it has said nothing yet (it is still waiting for more of the body). An answer that stops
    within `timeout_s` is returned as far as it came, and the caller's parse fails on it."""
    deadline = time.monotonic() + timeout_s
    raw = b""
    while True:
        head, sep, body = raw.partition(b"\r\n\r\n")
        if sep:
            match = re.search(rb"(?i)^content-length:\s*(\d+)", head, re.M)
            if len(body) >= (int(match.group(1)) if match else 0):
                return raw
        sock.settimeout(max(deadline - time.monotonic(), 0.01))
        try:
            chunk = sock.recv(4096)
        except socket.timeout:
            return raw or None
        if not chunk:
            return raw
        raw += chunk


def _heap_leave(port: int, host: str, leave: int) -> None:
    """Hold the heap so that `leave` bytes stay free (`/debug/heap-leave`); 0 gives it back."""
    status, _, doc = http_request_retry(port, "POST", "/debug/heap-leave", host=host, headers=JSON,
                                        body=json.dumps({"bytes": leave}).encode())
    assert status == 200 and (leave == 0 or doc["held"] > 0), (status, doc)


def _refused_503(raw: bytes) -> dict:
    assert raw.startswith(b"HTTP/1.1 503"), raw[:200]
    return json.loads(raw.split(b"\r\n\r\n", 1)[1])["error"]


def _record(workdir: Path, layout: str, unit: Emu, rows: dict) -> None:
    (workdir / f"heap-{layout}.json").write_text(json.dumps(rows, indent=2))
    print(f"heap table ({layout}):", json.dumps(rows))
    assert not PANIC.search(unit.log.read_text(errors="replace")), "the unit panicked"


def _ladder(unit: Emu, host: str, token: str, own_image: bytes, max_streams: int, busy_at: int | None, rows: dict) -> None:
    port = unit.port
    time.sleep(SETTLE_S)
    rows["idle"] = _heap(port, host, 0)
    streams: list[WsClient] = []
    try:
        for n in range(1, max_streams + 1):
            streams.append(_connect(port, host))
            rows[f"{n}_stream" + ("s" if n > 1 else "")] = _heap(port, host, n)
        # One more stream than the unit admits is refused 503, and the others keep answering.
        refused = _refused_upgrade(port, host)
        assert (refused.status, refused.body["error"]["code"]) == (503, "too_many_clients")
        for stream in streams:
            stream.ping()
        # All slots taken: an upload is refused 503 `too_many_clients` (one long-lived client each). A moment for the
        # connection of the refused upgrade and the pings to be given back (a request that finds every connection
        # task busy is reset by smoltcp, design D19 residual F5).
        time.sleep(3)
        sock = _upload(port, host, token, own_image)
        raw = _answer(sock, 20)
        sock.close()
        assert raw, "no answer to an upload with every long-lived slot taken"
        error = _refused_503(raw)
        assert error["code"] == "too_many_clients", error
        refused_row = _heap(port, host, max_streams)
        rows[f"{max_streams}_streams_and_an_upload_refused"] = {**refused_row, "answer": "503 too_many_clients"}
        # One slot freed. With `busy_at` streams open the heap no longer covers the upload block plus the reserve
        # (design D4): the upload is refused 503 `busy` before its PIN is hashed, nothing is taken, the streams stay
        # up and the next stream closed gives the heap back (m2-phases-energy-meter design A16).
        streams.pop().close()
        time.sleep(1)
        if busy_at == len(streams):
            _heap_leave(port, host, THREE_STREAMS_LEFT)
            sock = _upload(port, host, token, own_image)
            raw = _answer(sock, 20)
            sock.close()
            assert raw, "no answer to an upload with too little heap"
            error = _refused_503(raw)
            assert error["code"] == "busy", error
            busy_row = _heap(port, host, len(streams))
            rows[f"{len(streams)}_streams_and_an_upload_refused_busy"] = {**busy_row, "answer": "503 busy"}
            for stream in streams:
                stream.ping()
            _heap_leave(port, host, 0)
            streams.pop().close()
            time.sleep(1)
        # The upload runs (it takes the slot a stream gave up). On the station this is the 2-stream requirement: the
        # upload must be accepted (not answered before its body, then the stall ends it 400), floor held by `_heap`.
        sock = _upload(port, host, token, own_image)
        first = _answer(sock, 3)
        assert first is None, f"the upload was answered before its body: {first[:120] if first else first!r}"
        _send_body(sock, own_image)
        # The 10 s stall ends the upload; the figures are read `SETTLE_S` after the body and the socket is checked
        # unanswered right after the read, so a row read after the end is refused, not recorded.
        running = _heap(port, host, len(streams) + 1, running=sock)  # the streams left and the upload: one slot each
        rows[f"{len(streams)}_streams_and_an_upload_running"] = running
        for stream in streams:
            stream.ping()
        answer = _answer(sock, 30)  # the 10 s stall ends it: 400 `invalid_body`
        sock.close()
        assert answer and answer.startswith(b"HTTP/1.1 400"), answer[:200] if answer else answer
        rows["upload_ended"] = "400 invalid_body"
    finally:
        for stream in streams:
            stream.close()
    wait_until(lambda: _stats(port, host)["ws"]["clients"] == 0, timeout_s=15, what="every slot freed")


def test_scenario_four_long_lived_slots_on_the_station(image, chip, workdir):
    own_image = _app_image(image)
    nvs = nova_nvs_image(workdir, "station", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", ""])
    flash = copy_with_nvs(image, workdir, "station", nvs)
    emu = Emu(chip, flash, workdir / "station.log", timeout_s=900)
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=90, what="HTTP on the station address")
        wait_until(lambda: http_request_retry(emu.port, "GET", "/api/v1/state", host=STATION)[0] == 200,
                   timeout_s=30, what="the first state snapshot")
        rows: dict = {}
        _ladder(emu, STATION, _login(emu.port, STATION), own_image, 4, BUSY_AT_STATION, rows)
        rows["after"] = _heap(emu.port, STATION, 0)
        _record(workdir, "station", emu, rows)
    finally:
        time.sleep(2)
        emu.stop()


def test_scenario_one_long_lived_slot_on_the_access_point(image, chip, workdir):
    own_image = _app_image(image)
    nvs = nova_nvs_image(workdir, "ap", [])
    flash = copy_with_nvs(image, workdir, "ap", nvs)
    emu = Emu(chip, flash, workdir / "ap.log", ap_password=DEFAULT_AP_PSK, timeout_s=900)
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        wait_until(lambda: http_request_retry(emu.port, "GET", "/api/v1/state", host=AP_ADDRESS)[0] == 200,
                   timeout_s=30, what="the first state snapshot")
        rows: dict = {}
        _ladder(emu, AP_ADDRESS, _login(emu.port, AP_ADDRESS), own_image, 1, None, rows)
        rows["after"] = _heap(emu.port, AP_ADDRESS, 0)
        _record(workdir, "access-point", emu, rows)
    finally:
        time.sleep(2)
        emu.stop()


# ---- the held rows (m2-ota-not-while-charging 6.7) -------------------------------------------------------------------

HELD_NEED = 50_752  # work block 5,544 B + the held reserve 45,208 B (design D7)
FULL_NEED = 63_040  # work block 5,544 B + the full reserve 57,496 B
R7_RUNS = int(os.environ.get("NOVA_L2_R7_RUNS", "12"))
R7_SEED = 20261220
# The comparison with `main` is manual (about 35 min, needs the baseline image of `ci-run.sh nova baseline`).
r7_manual = pytest.mark.skipif(os.environ.get("NOVA_L2_R7_MAIN") != "1",
                               reason="manual one-off R7 comparison with main: NOVA_L2_R7_MAIN=1 and `ci-run.sh nova baseline`")


class _Logged:
    """What `_record` and the heap rows need of a unit: its console file."""

    def __init__(self, unit: dict):
        self.log, self.port = unit["emu_log"], unit["port"]


def _held_unit(image: Path, workdir: Path):
    """The chain unit with the vehicle unplugged (state A on a live link): a held upload's hold is proven."""
    import contextlib

    from ota_chain import ChainEmu, park_vehicle, wait_confirmed
    from test_reset import chain_unit

    @contextlib.contextmanager
    def run():
        with chain_unit(image, workdir / "held", emu_timeout="1800s") as unit:
            emu = ChainEmu(unit)
            wait_confirmed(emu)
            park_vehicle(emu, plugged=False)
            wait_until(lambda: _info_ok(unit["port"], STATION), timeout_s=60, what="HTTP")
            yield unit, emu
    return run()


def _held_upload_row(unit: dict, streams: list[WsClient], token: str, own_image: bytes, rows: dict, key: str,
                     expect_busy: bool) -> None:
    """An upload with `streams` open: accepted (not answered before its body, floor held, the upload one more slot)
    or refused 503 `busy` (streams kept, nothing taken). The rows are read 6 s after the last change."""
    port = unit["port"]
    sock = _upload(port, STATION, token, own_image)
    first = _answer(sock, 20 if expect_busy else 5)  # busy: after the proof wait (3 s) and the PIN
    if expect_busy:
        assert first, "no answer to an upload that the heap cannot hold"
        assert _refused_503(first)["code"] == "busy", first[:200]
        sock.close()
        rows[key] = {**_heap(port, STATION, len(streams)), "answer": "503 busy"}
        for stream in streams:
            stream.ping()
        return
    assert first is None, f"the upload was answered before its body: {first[:160] if first else first!r}"
    _send_body(sock, own_image)
    rows[key] = _heap(port, STATION, len(streams) + 1, running=sock)
    for stream in streams:
        stream.ping()
    answer = _answer(sock, 30)  # the 10 s stall ends it: 400 `invalid_body`


# --- with MQTT (m2-mqtt-client task 6.5) ---------------------------------------------------------------------------

def _mqtt_state(unit: dict) -> str:
    return get(unit)["status"]["state"]


def _running_upload(port: int, host: str, token: str, own_image: bytes) -> socket.socket:
    """An upload admitted and fed its first 100,000 B: not answered before its body (an answer within 5 s is a
    refusal, e.g. 503 `busy` from a yield that did not free the heap in time)."""
    sock = _upload(port, host, token, own_image)
    first = _answer(sock, 5)  # a refusal comes after the proof wait (3 s, no controller here) and the yield (0.5 s)
    assert first is None, f"the upload was answered before its body: {first[:200] if first else first!r}"
    _send_body(sock, own_image)
    return sock


def _ended_by_the_stall(sock: socket.socket) -> None:
    answer = _answer(sock, 30)
    sock.close()
    assert answer and answer.startswith(b"HTTP/1.1 400"), answer[:200] if answer else answer


def test_scenario_held_upload_beside_event_streams(image, chip, workdir):
    """2 streams + a held upload: accepted, `min_free` >= 32,768 B, the log says the hold was proven. 3 streams + a held
    upload with no other request in flight: accepted, free heap between the held and the full need. 3 streams + an upload
    with the link cut: 503 `busy` (the hold cannot be proven, the full reserve applies), streams kept, no reset."""
    from ota_chain import control_frames, forbidden_frames, HOLD_PROVEN, _log
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: no network task")
    own_image = _app_image(image)
    rows: dict = {}
    with _held_unit(image, workdir) as (unit, emu):
        port = unit["port"]
        token = _login(port, STATION)
        for n in (2, 3):
            streams = [_connect(port, STATION) for _ in range(n)]
            try:
                if n == 3:
                    _heap_leave(port, STATION, THREE_STREAMS_LEFT)
                settled = _heap(port, STATION, n)
                rows[f"{n}_streams"] = settled
                if n == 3:
                    assert HELD_NEED <= settled["free"] < FULL_NEED, \
                        f"3 streams leave {settled['free']} B: not between {HELD_NEED} and {FULL_NEED} B, the row proves nothing"
                start = len(_log(emu))
                _held_upload_row(unit, streams, token, own_image, rows, f"{n}_streams_and_a_held_upload_running", False)
                proven = HOLD_PROVEN.search(_log(emu)[start:])
                assert proven and proven.group(3) == "proven, held", _log(emu)[start:][-600:]
            finally:
                if n == 3:
                    _heap_leave(port, STATION, 0)
                for stream in streams:
                    stream.close()
            wait_until(lambda: _stats(port, STATION)["ws"]["clients"] == 0, timeout_s=20, what="every slot freed")
            time.sleep(SETTLE_S)
            # The release: the gate reopens, Nova's `$FE` follows after the dwell. Wait for it so that the next row starts
            # from an awake controller, and for the unit to settle.
            wait_until(lambda: any(b == "FE" for _, b in control_frames(_log(emu)[start:])), timeout_s=120,
                       what="Nova's `$FE` after the release", step_s=1.0)
        # The link cut: the hold cannot be proven, so the full reserve applies and 3 streams leave too little heap.
        from ota_chain import state_doc
        from test_smoke_chain import _control
        streams = [_connect(port, STATION) for _ in range(3)]
        try:
            _heap_leave(port, STATION, THREE_STREAMS_LEFT)
            assert _control(unit["relay_ctl"], "cut 600") == "ok"
            wait_until(lambda: state_doc(emu)["link"] == "down", timeout_s=60, what="the link down", step_s=0.5)
            _heap(port, STATION, 3)
            start = len(_log(emu))
            _held_upload_row(unit, streams, token, own_image, rows, "3_streams_and_an_upload_link_cut_refused_busy", True)
            for stream in streams:
                stream.ping()
        finally:
            _heap_leave(port, STATION, 0)
            for stream in streams:
                stream.close()
            _control(unit["relay_ctl"], "cut 0")
        wait_until(lambda: state_doc(emu)["link"] == "up", timeout_s=120, what="the link back", step_s=0.5)
        rows["after"] = _heap(port, STATION, 0)
        assert not forbidden_frames(_log(emu))
        _record(workdir, "held", _Logged(unit), rows)


def _r7(which: str, merged: Path, app: Path, workdir: Path, streams: int) -> dict:
    import random

    import ota_store
    rng = random.Random(R7_SEED)
    label = f"r7-{which}-{streams}s"
    rows = [ota_store.one_run(merged, app, workdir / label, rng, run=i + 1, lines=None, streams=streams)
            for i in range(R7_RUNS)]
    return ota_store.record(workdir / f"{label}.json", rows, f"R7 {which}, {streams} streams")


@r7_manual
@pytest.mark.parametrize("streams", [2, 1])
def test_scenario_r7_min_free_under_traffic_on_main(chip, workdir, streams):
    """The baseline of design R7 on `main` (0b89ac66, version suffix `base`): `streams` streams + an upload (the full
    reserve) + 4 extra sequential requests during a collecting installer store, `R7_RUNS` runs, the same seeds. Records
    the lowest `min_free` and the number of runs under 32,768 B. With 2 streams `main` answers 503 `busy` to every upload
    (the full need 61,773 B does not fit beside 2 streams and the upload's own connection: that refusal is the
    capacity this change adds), so the comparable baseline is 1 stream, which `main` admits."""
    from ota_chain import baseline_images
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: no network task")
    base = baseline_images()
    summary = _r7("main", base["base_merged"], base["base"], workdir, streams)
    if streams == 1:
        assert summary["admitted"] >= R7_RUNS - 2, summary


@r7_manual
@pytest.mark.parametrize("streams", [2, 1])
def test_scenario_r7_min_free_under_traffic_on_this_change(image, chip, workdir, streams):
    """The same runs on this change (the held reserve: the vehicle parked, the hold proven)."""
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: no network task")
    summary = _r7("this", image, _app_path(image), workdir, streams)
    assert summary["admitted"] >= R7_RUNS - 2, summary


def _app_path(merged: Path) -> Path:
    """The app image next to a merged one (`nova-test-esp32s3.merged.bin` -> `nova-test-esp32s3.bin`)."""
    app = merged.with_name(merged.name.replace(".merged.bin", ".bin"))
    assert app.is_file(), app
    return app


@r7_manual
def test_scenario_r7_decision_rule(workdir):
    """Design R7 decision rule: group 4 stops for an architect and owner decision if main never dips under 32,768 B
    while this change does, or this change has 3 or more runs under the floor than main, or its lowest `min_free` is more
    than 1,024 B below main's. Applied to each stream count; with 2 streams `main` admits no upload, so it never dips
    and any dip of this change triggers the first condition. The figures are recorded in design D7 and D9 whatever the
    outcome."""
    import json
    triggers = []
    for streams in (2, 1):
        mine, base = workdir / f"r7-this-{streams}s.json", workdir / f"r7-main-{streams}s.json"
        if not (mine.is_file() and base.is_file()):
            pytest.skip("the R7 runs did not all run")
        a = json.loads(mine.read_text())["summary"]
        b = json.loads(base.read_text())["summary"]
        under_a, under_b = a.get("runs_under_floor", 0), b.get("runs_under_floor", 0)
        low_a, low_b = a.get("min_free_lowest"), b.get("min_free_lowest")
        found = []
        if under_b == 0 and under_a > 0:
            found.append("main never dips while this change does")
        if under_a - under_b >= 3:
            found.append("3 or more runs under the floor than main")
        if low_a is not None and low_b is not None and low_a < low_b - 1024:
            found.append("lowest min_free more than 1,024 B below main's")
        print(f"R7 {streams} streams: this change lowest {low_a} B, {under_a} of {a['admitted']} under the floor; "
              f"main lowest {low_b} B, {under_b} of {b['admitted']} admitted under the floor; triggers {found}")
        triggers += [f"{streams} streams: {t}" for t in found]
    assert not triggers, f"R7 decision rule triggered: {triggers} (STOP group 4, report)"


def test_scenario_heap_rows_with_mqtt_on_the_station(image, chip, workdir):
    """Spec `mqtt` "Upload beside two streams and MQTT" and "Upload with MQTT disabled", design D2 and R8 (task 6.5):
    see the module doc. The figures go to `heap-station-mqtt.json` and into design D2 by hand."""
    if os.environ.get("NOVA_L2_MQTT") != "1":
        pytest.skip("NOVA_L2_MQTT not set")
    own_image = _app_image(image)
    with Broker() as broker:
        args, _ = nvs_args(broker)
        args += ["--mqtt-accept-commands", "--mqtt-home-assistant"]
        for name in ("soc", "range", "charge-time-left", "charge-limit"):
            args += [f"--vehicle-{name}-topic", f"nova/car/{name}/".ljust(52, "x")]  # the longest topic allowed
        nvs = nova_nvs_image(workdir, "station-mqtt", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "",
                                                       *args])
        flash = copy_with_nvs(image, workdir, "station-mqtt", nvs)
        emu = Emu(chip, flash, workdir / "station-mqtt.log", timeout_s=900)
        port, host = emu.port, STATION
        try:
            wait_until(lambda: _info_ok(port, host), timeout_s=90, what="HTTP on the station address")
            token = _login(port, host)
            unit = {"port": port, "emu_log": emu.log, "auth": {"Authorization": f"Bearer {token}"}}
            wait_state(unit, "connected", 90)
            rows: dict = {}
            time.sleep(SETTLE_S)
            rows["idle_mqtt_connected"] = _heap(port, host, 0)
            streams: list[WsClient] = []
            try:
                for n in (1, 2):
                    streams.append(_connect(port, host))
                    rows[f"{n}_stream{'s' if n > 1 else ''}_mqtt_connected"] = _heap(port, host, n)
                # "Upload beside two streams and MQTT": admitted after the session ended (`_heap` read `SETTLE_S`
                # before: the stats connection gave its buffers back).
                time.sleep(SETTLE_S)
                sock = _running_upload(port, host, token, own_image)
                rows["2_streams_mqtt_yielded_upload_running"] = _heap(port, host, 3, running=sock)
                yielded = _mqtt_state(unit)
                for stream in streams:
                    stream.ping()
                _ended_by_the_stall(sock)
                assert yielded == "yielded", f"MQTT state during the upload: {yielded}"
                # The upload ended without a restart: MQTT connects again (I10, timed in test_mqtt_yield.py).
                wait_state(unit, "connected", 30)
                rows["2_streams_mqtt_connected_after_the_upload"] = _heap(port, host, 2)
                # MQTT disabled: the same rows, and "Upload with MQTT disabled".
                put(unit, settings(broker, enabled=False))
                wait_state(unit, "disabled", 30)
                rows["2_streams_mqtt_off"] = _heap(port, host, 2)
                time.sleep(SETTLE_S)
                sock = _running_upload(port, host, token, own_image)
                rows["2_streams_mqtt_off_upload_running"] = _heap(port, host, 3, running=sock)
                disabled = _mqtt_state(unit)
                _ended_by_the_stall(sock)
                assert disabled == "disabled", f"MQTT state during the upload with MQTT disabled: {disabled}"
            finally:
                for stream in streams:
                    stream.close()
            wait_until(lambda: _stats(port, host)["ws"]["clients"] == 0, timeout_s=15, what="every slot freed")
            rows["idle_mqtt_off"] = _heap(port, host, 0)
            rows["session_heap_idle"] = rows["idle_mqtt_off"]["free"] - rows["idle_mqtt_connected"]["free"]
            rows["r8_yielded_minus_off"] = (rows["2_streams_mqtt_yielded_upload_running"]["free"]
                                            - rows["2_streams_mqtt_off_upload_running"]["free"])
            rows["main_stack_high_water"] = main_stack_high_water(emu.log, after_ms=_stats(port, host)["uptime_ms"])
            _record(workdir, "station-mqtt", emu, rows)
        finally:
            time.sleep(2)
            emu.stop()
    assert rows["main_stack_high_water"] <= STACK_BOUND, f"main stack high-water {rows['main_stack_high_water']} B"
    assert abs(rows["r8_yielded_minus_off"]) <= R8_BOUND, \
        f"R8: the upload beside 2 streams finds {rows['r8_yielded_minus_off']} B against MQTT off: {rows}"
