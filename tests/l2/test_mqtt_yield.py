"""L2: the MQTT session and firmware uploads (change m2-mqtt-client task 6.5; spec `mqtt` "A firmware upload ends the
MQTT session until the restart", "Only an authorized upload ends the MQTT session", "MQTT resumes after an upload that
does not restart Nova", "A settings change clears every reading", "An MQTT session never takes the heap below the
floor"; design D5 with F1, F2, I3, I9, I10, I11 and A28). The heap rows of the same task are in test_stream_heap.py.

One station unit (esp-emu, the `test` image, the `l2` fixture with an enabled MQTT record) and a Mosquitto broker on
the host (`mqtt_support.Broker`) for the whole module, with an observer on `<base>/#` subscribed before the unit
started. No controller: an upload needs none (its vehicle check is for foreign images). Uploads are raw sockets with
the unit's own app image and its full `Content-Length`; what is sent of the body, and when the socket closes, makes
the case:
- `test_scenario_upload_with_a_wrong_pin` and `test_scenario_second_upload_during_an_upload` (I11): no `mqtt:` state
  line and no `offline` at the broker for the refused request; the second one is refused by the update latch while the
  first runs, and MQTT stays `yielded` until the first ends;
- `test_scenario_upload_abandoned` (I9, I10, F1), the client gone in the middle of a sector and right after a sector
  boundary (the FIN arrives while that sector is with the `config` task): no attempt (`mqtt: connecting`) before the
  `config` task drops the update (`ota: upload N: went away, its update dropped`), one within 2000 ms after it. This
  firmware never drops the upload's HTTP future in the middle of a sector (picoserve polls the handler to its end), so
  the case F1 guards, the resume token gone while upload memory remains, is this window between the HTTP future's end
  and `forget_ended`, in both variants;
- `test_scenario_upload_refused` (I10): an image refused by its parser after the yield (`ota: upload refused (422
  invalid_image)`, the work block freed with the future), an attempt within 2000 ms of that line;
- `test_scenario_settings_stored_during_an_upload` (I3): another L1 topic stored while MQTT is `yielded` empties the
  L1 reading in the PUT's own answer, and it stays empty until a message on the new topic after the resume;
- `test_scenario_low_heap` (spec "Low heap", on a broker of its own): `/debug/heap-leave` holds heap while the broker is away, the next
  attempt is refused `no_memory` (`mqtt: session ended: NoMemory`), retried after the backoff, no reset, the readings
  keep their receive time; the heap released, Nova connects;
- `test_scenario_upload_while_connected` (last: the unit restarts): a whole image uploaded while connected; the status
  reads `yielded` while it runs, the broker publishes `offline` within 5 s of the admission, the grid power reading
  keeps its receive time and a message sent meanwhile is not received, no attempt until the restart (no `mqtt:
  connecting` between `mqtt: yielded` and the next banner), and the unit connects again after it; then the main
  stack's high-water mark over the module is at most 24,576 B (final safety review S1).

Device and host clocks: console lines carry the guest's milliseconds; the broker's messages the host's
`time.monotonic()`. `_Clock` maps one to the other from a `/debug/stats` read, scaled by the guest's pace (0.8 to 1.25
guest s per host s, else the timing bound does not apply and the test says so). Figures (the will after the yield,
A28; the PIN login time) go to `artifacts/mqtt-yield/figures.txt`.

L2 evidence only: esp-emu's network and clock, Mosquitto 2.1.4 in Docker. Switched on by NOVA_L2_HTTP=1 and
NOVA_L2_MQTT=1 (ci-run.sh sets both on esp32s3).
"""
import base64
import contextlib
import json
import os
import re
import shutil
import socket
import threading
import time
from pathlib import Path

import pytest

from console_support import api, pytest_missing
from margins import EMU_SLACK_S
from mqtt_support import (BASE, STACK_BOUND, TOPICS, Broker, get, main_stack_high_water, measurements, nvs_args, put,
                          readings_of, settings, states_in_log, status_of, wait_reading, wait_state)
from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import STATION, Emu, _info_ok, http_request, wait_until
from test_stream_heap import ROUTE, _answer, _app_image

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

AVAILABILITY = f"{BASE}/availability"
POWER, L1 = TOPICS["grid_power_topic"], TOPICS["grid_current_l1_topic"]
SECTOR = 4096
RESUME_BOUND_MS = 2000  # I10
WILL_BOUND_S = 5  # spec "Upload while connected"; read on the broker's host clock, so asserted with a margin
PACE_RANGE = (0.8, 1.25)
_LINE = r"^\s*(\d+) +\w+ +[\w:]+: "
YIELDED = re.compile(_LINE + r"mqtt: yielded$", re.M)
CONNECTING = re.compile(_LINE + r"mqtt: connecting$", re.M)
UPDATE_DROPPED = re.compile(_LINE + r"ota: upload \d+: went away, its update dropped$", re.M)
REFUSED = re.compile(_LINE + r"ota: upload refused \((\d+) (\w+)\)$", re.M)
BODY_STOPPED = re.compile(_LINE + r"ota: upload \d+: the body stopped at (\d+) of \d+ B$", re.M)
NO_MEMORY = re.compile(_LINE + r"mqtt: session ended: NoMemory$", re.M)
PANIC = re.compile(r"panicked at|PANIC|Guru Meditation|abort\(\)")
# The boot banner (the bare `nova-esp32 ` of test_reset.py also matches `ota: upload N switched to nova-esp32 ...`).
BOOT = re.compile(r"^\s*\d+ INFO +nova_esp32::__main: nova-esp32 ", re.M)
SESSION_TCP = re.compile(_LINE + r"mqtt: session ended: Tcp$", re.M)
HEAP_PERIODIC = re.compile(r"^\s*(\d+) INFO\s+nova_esp32::heap: HEAP periodic: free=(\d+) ", re.M)
LEAVE_REQUEST = 4_096  # what a `/debug/heap-leave` request holds while it measures, at least (L2, 2026-12-20)


def _artifacts() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt-yield"
    base.mkdir(parents=True, exist_ok=True)
    return base


def _figures(name: str, figures: dict) -> None:
    line = f"6.5 {name}: {json.dumps(figures, sort_keys=True)}"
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


@pytest.fixture(scope="module")
def unit():
    image = _image()
    workdir = _artifacts() / "unit"
    shutil.rmtree(workdir, ignore_errors=True)
    workdir.mkdir(parents=True)
    with Broker() as home, home.subscribe(f"{BASE}/#") as sub:
        args, _ = nvs_args(home)
        nvs = nova_nvs_image(workdir, "unit", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "", *args])
        emu = Emu("esp32s3", copy_with_nvs(image, workdir, "unit", nvs), workdir / "emu.log", timeout_s=5400)
        try:
            wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=120, what="HTTP on the station address")
            started = time.monotonic()
            status, _, doc = http_request(emu.port, "POST", "/api/v1/auth/login",
                                          headers={"Content-Type": "application/json"},
                                          body=json.dumps({"pin": TEST_PIN}).encode(), timeout=60)
            login_s = time.monotonic() - started
            assert status == 200, (status, doc)
            u = {"port": emu.port, "emu_log": emu.log, "auth": {"Authorization": f"Bearer {doc['token']}"},
                 "broker": home, "sub": sub, "emu": emu, "own_image": _app_image(image), "login_host_s": login_s}
            wait_state(u, "connected", 90)
            yield u
        finally:
            text = emu.stop()
            assert not PANIC.search(text), "the unit panicked"


# --- helpers ---------------------------------------------------------------------------------------------------------

def _log(unit) -> str:
    return unit["emu_log"].read_text(errors="replace")


def _uptime_ms(unit) -> int:
    status, _, doc = http_request(unit["port"], "GET", "/debug/stats", timeout=20)
    assert status == 200, (status, doc)
    return doc["uptime_ms"]


class _Clock:
    """Guest milliseconds to host `time.monotonic()`: an anchor read now, the pace measured by `stop()`."""

    def __init__(self, unit):
        self.unit = unit
        before = time.monotonic()
        self.guest_ms = _uptime_ms(unit)
        self.host = (before + time.monotonic()) / 2
        self.ratio = 1.0

    def stop(self) -> "_Clock":
        before = time.monotonic()
        guest_ms = _uptime_ms(self.unit)
        host = (before + time.monotonic()) / 2
        self.ratio = (guest_ms - self.guest_ms) / 1000 / (host - self.host)
        assert PACE_RANGE[0] <= self.ratio <= PACE_RANGE[1], \
            f"esp-emu ran at {self.ratio:.2f} guest s per host s: the timing bounds of this test do not apply"
        return self

    def host_of(self, guest_ms: int) -> float:
        return self.host + (guest_ms - self.guest_ms) / 1000 / self.ratio


def _on_home(unit) -> None:
    """Stored for the broker `home` and connected, whatever the test before left."""
    home, sub = unit["broker"], unit["sub"]
    want, doc = settings(home), {**get(unit), **measurements(unit)}
    if all(doc[k] == want[k] for k in ("enabled", "host", "port", "base_topic", *TOPICS)) and not doc["password_set"]:
        wait_state(unit, "connected", 90)
        return
    mark = sub.mark()
    put(unit, want)
    sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=90)  # the new session, after its SUBSCRIBEs
    wait_state(unit, "connected", 30)


def _open_upload(unit, pin: str = TEST_PIN, length: int | None = None) -> socket.socket:
    """The headers of an upload of the unit's own image (its whole `Content-Length` unless `length`)."""
    sock = socket.create_connection(("127.0.0.1", unit["port"]), timeout=60)
    token = unit["auth"]["Authorization"]
    head = (f"POST {ROUTE} HTTP/1.1\r\nHost: {STATION}\r\nAuthorization: {token}\r\n"
            f"Nova-Installer-Pin: {base64.b64encode(pin.encode()).decode()}\r\n"
            f"Content-Type: application/octet-stream\r\n"
            f"Content-Length: {len(unit['own_image']) if length is None else length}\r\n\r\n")
    sock.sendall(head.encode())
    return sock


def _fresh_session(unit) -> None:
    """A session that is still valid (an upload request does not log in again on its own)."""
    assert api(unit, "GET", "/api/v1/installer/mqtt", session=True)[0] == 200


def _admitted(unit, mark: int, timeout_s: float = 30) -> int:
    """Guest ms of the first `mqtt: yielded` after the log offset `mark`."""
    m = wait_until(lambda: YIELDED.search(_log(unit), mark), timeout_s=timeout_s, what="`mqtt: yielded`", step_s=0.1)
    return int(m.group(1))


def _first(regex: re.Pattern, text: str, after_ms: int = -1) -> int | None:
    return next((int(m.group(1)) for m in regex.finditer(text) if int(m.group(1)) >= after_ms), None)


def _receive_ms(unit, key: str) -> tuple[int | None, int]:
    """(value, guest receive time) of a reading: the guest's uptime less the reading's age, read just before it, so the
    estimate is late by at most the round trip of the two reads."""
    up = _uptime_ms(unit)
    r = readings_of(unit)[key]
    assert r is not None, f"no {key} reading"
    return r.get("value_milli"), up - r["age_ms"]


def _resumed_after(unit, release_ms: int, what: str) -> dict:
    """I10: the first `mqtt: connecting` after the release, within `RESUME_BOUND_MS` of it, then connected again."""
    m = wait_until(lambda: _first(CONNECTING, _log(unit), release_ms), timeout_s=30,
                   what=f"an attempt after {what}", step_s=0.2)
    wait_state(unit, "connected", 60)
    return {"release_ms": release_ms, "attempt_ms": m, "attempt_after_release_ms": m - release_ms}


class _Trickle:
    """Keeps an upload alive: `chunk` bytes of the image every `period_s` (the unit ends an upload after 10 s without
    a byte), until `stop()`."""

    def __init__(self, sock: socket.socket, image: bytes, sent: int, chunk: int = 256, period_s: float = 2.0):
        self.sock, self.image, self.sent, self.chunk, self.period_s = sock, image, sent, chunk, period_s
        self.halt = threading.Event()
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self) -> None:
        while not self.halt.wait(self.period_s):
            try:
                self.sock.sendall(self.image[self.sent:self.sent + self.chunk])
                self.sent += self.chunk
            except OSError:
                return

    def stop(self) -> None:
        self.halt.set()
        self.thread.join(timeout=10)


# --- I11 -------------------------------------------------------------------------------------------------------------

def test_scenario_upload_with_a_wrong_pin(unit):
    """Spec "Upload with a wrong PIN" (I11): MQTT connected, an upload with a wrong step-up PIN is refused 401
    `wrong_pin`; no `mqtt:` state line follows, the session's `connected_for_ms` keeps growing and the broker publishes
    no `offline`."""
    _on_home(unit)
    _fresh_session(unit)
    sub, start = unit["sub"], len(_log(unit))
    before, mark = status_of(unit), sub.mark()
    sock = _open_upload(unit, pin="000000")
    raw = _answer(sock, 60)
    sock.close()
    assert raw and raw.startswith(b"HTTP/1.1 401"), raw[:200] if raw else raw
    assert json.loads(raw.split(b"\r\n\r\n", 1)[1])["error"]["code"] == "wrong_pin", raw[:300]
    time.sleep(3)
    after = status_of(unit)  # `api` logs in again if the wrong PIN ended the session
    lines = states_in_log(_log(unit)[start:])
    _figures("wrong PIN", {"connected_for_ms": [before["connected_for_ms"], after["connected_for_ms"]], "lines": lines})
    assert after["state"] == "connected" and not lines, (after, lines)
    assert after["connected_for_ms"] > before["connected_for_ms"], (before, after)
    assert not [m for m in sub.since(mark, AVAILABILITY) if m.payload == "offline"], "the session ended"


def test_scenario_second_upload_during_an_upload(unit):
    """Spec "Second upload during an upload" (I11): the first upload runs with MQTT `yielded`; a second request with the
    right PIN is refused by the update latch (409 `update_in_progress`, before its PIN is hashed); MQTT stays `yielded`
    with no attempt until the first upload ends (abandoned here), then resumes (I10)."""
    _on_home(unit)
    _fresh_session(unit)
    mark = len(_log(unit))
    first = _open_upload(unit)
    first.sendall(unit["own_image"][:1024])
    trickle = _Trickle(first, unit["own_image"], 1024)
    try:
        yielded_ms = _admitted(unit, mark)
        second = _open_upload(unit)
        raw = _answer(second, 30)
        second.close()
        assert raw and raw.startswith(b"HTTP/1.1 409"), raw[:200] if raw else raw
        assert json.loads(raw.split(b"\r\n\r\n", 1)[1])["error"]["code"] == "update_in_progress", raw[:300]
        time.sleep(2)
        st = status_of(unit)
        assert st["state"] == "yielded", st
        assert _first(CONNECTING, _log(unit), yielded_ms) is None, "an attempt while the first upload runs"
    finally:
        trickle.stop()
        first.close()
    # Under one sector was sent: no update in the `config` task, the work block and the token go with the HTTP future,
    # whose end is the refusal line (logged once `receive` returned).
    def first_ended(text: str):
        return next((m for m in REFUSED.finditer(text, mark) if m.group(3) == "invalid_body"), None)

    text = wait_until(lambda: (t := _log(unit)) and first_ended(t) and t, timeout_s=30, what="the first upload's end")
    release_ms = int(first_ended(text).group(1))
    early = [ms for ms, s in states_in_log(text[mark:]) if s == "connecting" and yielded_ms <= ms < release_ms]
    assert not early, f"an attempt before the first upload ended: {early}"
    figures = _resumed_after(unit, release_ms, "the first upload's end")
    _figures("second upload", figures)
    assert figures["attempt_after_release_ms"] <= RESUME_BOUND_MS, figures


# --- I9, I10 ---------------------------------------------------------------------------------------------------------

@pytest.mark.parametrize("sent", [SECTOR + SECTOR // 2, 2 * SECTOR], ids=["mid-sector", "during-a-sector-write"])
def test_scenario_upload_abandoned(unit, sent):
    """Spec "Upload abandoned" (I9, I10, F1): MQTT connected, the client sends `sent` bytes of the image and closes.
    The first sector went to the `config` task, which holds the update (and its block while a sector is written) until
    `forget_ended`: no `mqtt: connecting` between `mqtt: yielded` and `ota: upload N: went away, its update dropped`,
    and one within 2000 ms of that line. `during-a-sector-write` closes right after a sector boundary, so the FIN
    arrives while that sector is being written."""
    _on_home(unit)
    _fresh_session(unit)
    mark = len(_log(unit))
    sock = _open_upload(unit)
    yielded_ms = None
    try:
        first = _answer(sock, 3)
        assert first is None, f"the upload was answered before its body: {first[:200] if first else first!r}"
        yielded_ms = _admitted(unit, mark)
        sock.sendall(unit["own_image"][:sent])
    finally:
        sock.close()
    text = wait_until(lambda: (t := _log(unit)) and UPDATE_DROPPED.search(t, mark) and t, timeout_s=30,
                      what="the `config` task to drop the update")
    release_ms = int(UPDATE_DROPPED.search(text, mark).group(1))
    early = [ms for ms, s in states_in_log(text[mark:]) if s == "connecting" and yielded_ms <= ms < release_ms]
    figures = _resumed_after(unit, release_ms, "the update dropped")
    figures.update({"sent": sent, "yielded_ms": yielded_ms,
                    "body_stopped": [(int(m.group(1)), int(m.group(2))) for m in BODY_STOPPED.finditer(text, mark)]})
    _figures(f"upload abandoned ({sent} B)", figures)
    assert not early, f"an attempt while the upload's memory existed: {early} ({figures})"
    assert figures["attempt_after_release_ms"] <= RESUME_BOUND_MS, figures


def test_scenario_upload_refused(unit):
    """Spec "Upload refused" (I10): MQTT connected, the upload yields, then its first bytes are not an image (422
    `invalid_image` from the parser, the work block freed with the upload's future, no sector written); an attempt
    comes within 2000 ms of the refusal's console line."""
    _on_home(unit)
    _fresh_session(unit)
    mark = len(_log(unit))
    sock = _open_upload(unit)
    try:
        first = _answer(sock, 3)
        assert first is None, f"the upload was answered before its body: {first[:200] if first else first!r}"
        yielded_ms = _admitted(unit, mark)
        sock.sendall(b"\x00" * 1024)
        raw = _answer(sock, 30)
    finally:
        sock.close()
    text = wait_until(lambda: (t := _log(unit)) and REFUSED.search(t, mark) and t, timeout_s=30, what="the refusal")
    refused = REFUSED.search(text, mark)
    assert (refused.group(2), refused.group(3)) == ("422", "invalid_image"), refused.group(0)
    release_ms = int(refused.group(1))
    early = [ms for ms, s in states_in_log(text[mark:]) if s == "connecting" and yielded_ms <= ms < release_ms]
    figures = _resumed_after(unit, release_ms, "the refusal")
    figures["answer"] = raw[:12].decode(errors="replace") if raw else None
    _figures("upload refused", figures)
    assert not early, f"an attempt before the refusal: {early}"
    assert figures["attempt_after_release_ms"] <= RESUME_BOUND_MS, figures


# --- I3 --------------------------------------------------------------------------------------------------------------

def test_scenario_settings_stored_during_an_upload(unit):
    """Spec "Settings stored during an upload" (I3): the L1 reading is 12000 and MQTT `yielded` for an upload; another
    L1 topic is stored: the reading is empty in the PUT's own answer and in the next read, stays empty while the upload
    runs (a message on the new topic cannot arrive), and after the resume a message on the new topic is received and
    one on the old topic is not."""
    _on_home(unit)
    home = unit["broker"]
    home.publish(L1, "12")
    wait_reading(unit, "grid_current_l1", lambda r: r and r.get("value_milli") == 12_000)
    _fresh_session(unit)
    mark = len(_log(unit))
    sock = _open_upload(unit)
    sock.sendall(unit["own_image"][:1024])
    trickle = _Trickle(sock, unit["own_image"], 1024)
    moved = "nova/meter/grid_current_l1_moved"
    try:
        _admitted(unit, mark)
        assert readings_of(unit)["grid_current_l1"]["value_milli"] == 12_000
        answer = put(unit, settings(home, grid_current_l1_topic=moved))
        assert answer["readings"]["grid_current_l1"] is None, answer
        home.publish(moved, "7")
        time.sleep(2)
        st = status_of(unit)
        assert st["state"] == "yielded" and readings_of(unit)["grid_current_l1"] is None, st
    finally:
        trickle.stop()
        sock.close()
    wait_state(unit, "connected", 60)
    home.publish(L1, "13")
    time.sleep(2)
    assert readings_of(unit)["grid_current_l1"] is None, "a message on the old topic was received"
    home.publish(moved, "8")
    wait_reading(unit, "grid_current_l1", lambda r: r and r.get("value_milli") == 8_000)


# --- "Low heap" ------------------------------------------------------------------------------------------------------

def _heap_leave(unit, leave: int) -> dict:
    status, _, doc = http_request(unit["port"], "POST", "/debug/heap-leave", headers={"Content-Type": "application/json"},
                                  body=json.dumps({"bytes": leave}).encode(), timeout=20)
    assert status == 200, (status, doc)
    return doc


def _idle_free(unit) -> int:
    """The free heap with no request in flight: `/debug/stats` reads it with its own request's 4,096 B held (2,048 B
    request and 2,048 B reply buffer)."""
    status, _, doc = http_request(unit["port"], "GET", "/debug/stats", timeout=20)
    assert status == 200, (status, doc)
    return doc["heap"]["free"] + 4096


def test_scenario_low_heap(unit):
    """Spec "Low heap", on a broker of its own (a stopped broker ends the module's observer): the broker goes away;
    once the backoff is long (four refused attempts: the next one about 32 s away), `/debug/heap-leave` holds heap so
    that a session's memory would leave less than the 32 KiB floor, and the broker comes back. Each attempt is refused
    `no_memory` (the console's `mqtt: session ended: NoMemory`, no connection) and retried after the backoff, the unit
    does not reset. The heap released, Nova connects, and the grid power reading kept its receive time (its age grew
    through the outage).

    The heap left. A session needs the floor plus its memory `M` (6,056 B at L2): the free heap with the session down
    less the free heap while connected. An HTTP request needs the floor plus its 2,048 B request buffer (34,816 B). The
    hold aims at 1.5 to 2.5 KB under `32,768 + M`: `heap-leave` stops at most 1 KiB above `bytes`, measured while its
    own request holds 4,096 or 6,144 B (both seen at L2 on 2026-12-20), so the idle free heap is read back from the
    console's `HEAP periodic` line (every 10 s, not over HTTP: no status is read while the heap is held) and one more
    round holds the difference when it is above `32,768 + M - 512`."""
    with Broker() as broker:
        # Right after the PUT the status may still show the old session's `connected`, and a message published then
        # reaches the new broker before Nova's SUBSCRIBE (nightly 51002946511). So the new session's `online` first; it goes out
        # after the SUBSCRIBEs.
        with broker.subscribe(AVAILABILITY) as sub:
            put(unit, settings(broker))
            sub.wait(AVAILABILITY, "online", timeout_s=60)
        wait_state(unit, "connected", 20)
        broker.publish(POWER, "1500")
        wait_reading(unit, "grid_power", lambda r: r and r.get("value_milli") == 1_500_000)
        value, received = _receive_ms(unit, "grid_power")
        time.sleep(6)  # the requests above gave their buffers back
        connected_free = _idle_free(unit)
        banners, mark = len(BOOT.findall(_log(unit))), len(_log(unit))
        broker.stop()
        try:
            wait_until(lambda: len(SESSION_TCP.findall(_log(unit), mark)) >= 5, timeout_s=60,
                       what="the session's end and four refused attempts", step_s=0.5)
            down_free = _idle_free(unit)
            session = down_free - connected_free
            need = 32_768 + session
            leave = need - 2_560 - LEAVE_REQUEST
            rounds: list = []
            for _ in range(2):
                time.sleep(6)
                held_mark = len(_log(unit))
                held = _heap_leave(unit, leave)
                periodic = wait_until(lambda: HEAP_PERIODIC.search(_log(unit), held_mark), timeout_s=15,
                                      what="a `HEAP periodic` line during the hold", step_s=0.5)
                idle_held = int(periodic.group(2))
                rounds.append({"leave": leave, "held": held, "idle": idle_held})
                if idle_held < need - 512:
                    break
                leave -= idle_held - (need - 2_048)  # the request held more than `LEAVE_REQUEST`: hold that much more
            assert 34_816 <= idle_held < need - 512, f"the hold missed its window: session {session} B, {rounds}"
            broker.resume()
            wait_until(lambda: len(NO_MEMORY.findall(_log(unit), mark)) >= 2, timeout_s=150,
                       what="two attempts refused `no_memory`", step_s=1)
            text = _log(unit)
            refusals = [int(m.group(1)) for m in NO_MEMORY.finditer(text, mark)]
            connected_meanwhile = [ms for ms, st in states_in_log(text[mark:]) if st == "connected"]
        finally:
            _heap_leave(unit, 0)
            with contextlib.suppress(Exception):
                broker.resume()
        wait_state(unit, "connected", 120)
        st = status_of(unit)
        value_after, received_after = _receive_ms(unit, "grid_power")
        figures = {"connected_free": connected_free, "down_free": down_free, "session_bytes": session,
                   "hold_rounds": rounds, "refusals_ms": refusals,
                   "receive_ms": [received, received_after], "last_error_after": st["last_error"]}
        _figures("low heap", figures)
        assert not connected_meanwhile, f"a session while the heap was held: {connected_meanwhile} ({figures})"
        assert refusals[1] - refusals[0] >= 1500, f"the refused attempt was retried without the backoff: {figures}"
        assert (value_after, abs(received_after - received) <= 1500) == (value, True), figures
        assert len(BOOT.findall(_log(unit))) == banners, "the unit restarted"
        broker.publish(POWER, "1600")
        wait_reading(unit, "grid_power", lambda r: r and r.get("value_milli") == 1_600_000)


# --- the whole update (restarts the unit: last) ----------------------------------------------------------------------

def test_scenario_upload_while_connected(unit):
    """Spec "Upload while connected" and "Upload beside two streams and MQTT" without the streams (those are the heap
    rows of test_stream_heap.py): MQTT connected, a whole image uploaded. The status reads `yielded` while it runs, the
    broker publishes `offline` within 5 s (device time) of the admission (`mqtt: yielded`, logged within a 20 ms tick
    of it; A28: the abort's RST makes Mosquitto publish the will at once, the figure is recorded), the grid power
    reading keeps its receive time and a message published meanwhile is not received, the upload switches and the unit
    restarts with no `mqtt: connecting` between `mqtt: yielded` and the banner, then connects again with empty readings."""
    _on_home(unit)
    home, sub = unit["broker"], unit["sub"]
    home.publish(POWER, "1500")
    wait_reading(unit, "grid_power", lambda r: r and r.get("value_milli") == 1_500_000)
    value, received = _receive_ms(unit, "grid_power")
    _fresh_session(unit)
    clock, mark, sub_mark = _Clock(unit), len(_log(unit)), sub.mark()
    banners = len(BOOT.findall(_log(unit)))
    sock = _open_upload(unit)
    sent_at = time.monotonic()
    answer: list = []

    def body() -> None:
        try:
            sock.sendall(unit["own_image"])
            answer.append(_answer(sock, 300))
        except OSError as e:
            answer.append(repr(e).encode())

    try:
        first = _answer(sock, 3)
        assert first is None, f"the upload was answered before its body: {first[:200] if first else first!r}"
        sender = threading.Thread(target=body, daemon=True)
        sender.start()
        yielded_ms = _admitted(unit, mark)
        will = sub.wait(AVAILABILITY, "offline", mark=sub_mark, timeout_s=30, what="the will `offline`")
        st = status_of(unit)
        value_during, received_during = _receive_ms(unit, "grid_power")
        home.publish(POWER, "1700")
        time.sleep(2)
        later = readings_of(unit)["grid_power"]
        clock.stop()
        sender.join(timeout=400)
    finally:
        sock.close()
    raw = answer[0] if answer else None
    wait_until(lambda: len(BOOT.findall(_log(unit))) > banners, timeout_s=120, what="the restart after the switch")
    text = _log(unit)
    restart_at = BOOT.search(text, mark).start()
    attempts = [ms for ms, s in states_in_log(text[mark:restart_at]) if s == "connecting" and ms >= yielded_ms]
    will_after_yield_s = clock.ratio * (will.at - clock.host_of(yielded_ms))
    figures = {"answer": raw[:12].decode(errors="replace") if raw else None, "status": st["state"],
               "will_after_yield_device_s": round(will_after_yield_s, 2),
               "will_after_request_host_s": round(will.at - sent_at, 2), "pace": round(clock.ratio, 3),
               "receive_ms": [received, received_during], "reading_after_publish": later,
               "login_host_s": round(unit["login_host_s"], 2)}
    _figures("upload while connected", figures)
    assert raw and raw.startswith(b"HTTP/1.1 202"), figures
    assert st["state"] == "yielded", figures
    assert will_after_yield_s <= WILL_BOUND_S + EMU_SLACK_S, f"the will came {will_after_yield_s:.1f} device s after the yield"
    assert (value_during, abs(received_during - received) <= 1500) == (value, True), figures
    assert later and later.get("value_milli") == 1_500_000, f"a message was received while yielded: {figures}"
    assert not attempts, f"an MQTT attempt before the restart: {attempts}"
    wait_until(lambda: _info_ok(unit["port"], STATION), timeout_s=120, what="HTTP after the restart")
    first_doc = wait_until(lambda: measurements(unit), timeout_s=60, what="the measurements after the restart")
    assert all(v is None for v in first_doc["readings"].values()), first_doc["readings"]
    wait_state(unit, "connected", 90)
    # S1: the main stack over the module (both boots: the mark is a running maximum, sampled every 10 s, so the first
    # boot's last sample covers every test before this one and this upload up to its last 10 s).
    top = main_stack_high_water(unit["emu_log"], after_ms=_uptime_ms(unit))
    _figures("main stack high-water", {"bytes": top})
    assert top <= STACK_BOUND, f"main stack high-water {top} B"
