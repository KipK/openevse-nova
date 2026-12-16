"""Shared helpers of the debug-console L2 scenarios of group 5 (change m1-debug-console): `test_console_chain.py`
(a charging unit, one chain for the module) and `test_console_load.py` (`$FR` and the console flood, one chain per
core layout).

L2 only: esp-emu, a simulated controller behind nova-rapi-relay `--augment`. Nothing here is hardware evidence.

- `ConsoleReader`: a stream client without a token that subscribes to the console and keeps every line, with the
  host time it arrived and the cursor it holds, reconnecting with that cursor; the oracle for what the console
  shows.
- `RelayClock`: converts host `time.monotonic()` to the relay's frame-log time, so a request sent by the harness can
  be compared with the relay's timestamps (the relay logs milliseconds since its own start).
- relay log parsing: Nova's frames with the sequence id of the reply that answered them.
- thin API helpers: login that survives a session ending, the console toggle and command routes, the simulator.
"""
import http.client
import json
import re
import select
import threading
import time
import urllib.request

import pytest

from nvs_support import TEST_PIN
from test_http import STATION, http_request, wait_until
from test_smoke_chain import _control
from ws_client import Closed, HandshakeRefused, WsClient

JSON = {"Content-Type": "application/json"}
TOGGLE = "/api/v1/installer/console"
COMMAND = "/api/v1/installer/console/rapi"
BANNER = "nova-esp32 "
# Timestamp fields to ignore when a text is searched for a secret: `<ms> INFO  target: ...` and `rapi: <ms> TX`.
_LINE_MS = re.compile(r"^ *\d+ ")
_RAPI_MS = re.compile(r"rapi: \d+ ")


# --- the console as a client sees it --------------------------------------------------------------------------

class ConsoleReader(threading.Thread):
    """A client of `/api/v1/events` with no `Authorization` that subscribes to the console and keeps reading.

    `lines` holds `(host_time, line)` for every whole line received; `messages` every console message without its
    text (`t`, `boot`, `next`, `dropped`, `restarted`, `rapi_console`), `state_times` the host time of every `state`
    message. A session Nova ends is reopened with the cursor of the last message (`reconnects`). `pause()` stops
    reading (the socket stays open: a stalled reader); `resume()` reads on."""

    def __init__(self, port: int, *, subscribe: bool = True):
        super().__init__(daemon=True)
        self.port, self.subscribe = port, subscribe
        self.lines: list[tuple[float, str]] = []
        self.messages: list[dict] = []
        self.state_times: list[float] = []
        self.reconnects = 0
        self.cursor: tuple[int, str] | None = None  # (next, boot) of the last console message
        self._halt = threading.Event()
        self._paused = threading.Event()
        self._lock = threading.Lock()
        self.error: BaseException | None = None

    def pause(self) -> None:
        self._paused.set()

    def resume(self) -> None:
        self._paused.clear()

    def stop(self) -> None:
        self._halt.set()
        self.join(timeout=10)

    def run(self) -> None:
        ws = None
        try:
            while not self._halt.is_set():
                if ws is None:
                    try:
                        ws = WsClient.connect(self.port, host=STATION, timeout=10)
                    except (OSError, Closed, HandshakeRefused):
                        time.sleep(0.5)
                        continue
                    last_rx = time.monotonic()
                    if self.subscribe:
                        sub = {"console": {"after": self.cursor[0], "boot": self.cursor[1]} if self.cursor else {}}
                        ws.send(0x1, json.dumps(sub).encode())
                if self._paused.is_set():
                    time.sleep(0.05)
                    continue
                try:
                    # Wait for data without reading: a timeout in the middle of a frame would lose its header.
                    if not ws._buf and not select.select([ws.sock], [], [], 0.5)[0]:
                        # Nova sends a state every 5 s at least: a stream silent for 15 s is dead (after a restart
                        # of the guest the host side of the connection is not always closed).
                        if time.monotonic() - last_rx > 15:
                            raise Closed("silent")
                        continue
                    last_rx = time.monotonic()
                    message = ws.recv_json(timeout=15.0)
                except (OSError, Closed, ValueError):
                    ws.close()
                    ws = None
                    self.reconnects += 1
                    continue
                self._take(message)
        except BaseException as e:  # noqa: BLE001 - reported by `check()`
            self.error = e
        finally:
            if ws is not None:
                ws.close()

    def _take(self, message: dict) -> None:
        now = time.monotonic()
        with self._lock:
            if message.get("type") == "state":
                self.state_times.append(now)
            elif message.get("type") == "console":
                self.cursor = (message["next"], message["boot"])
                self.messages.append({**{k: v for k, v in message.items() if k != "text"}, "t": now})
                self.lines.extend((now, line) for line in message["text"].splitlines())

    def check(self) -> None:
        assert self.error is None, f"the reader thread died: {self.error!r}"

    # --- queries ---
    def mark(self) -> int:
        with self._lock:
            return len(self.lines)

    def since(self, mark: int) -> list[str]:
        with self._lock:
            return [line for _, line in self.lines[mark:]]

    def timed_since(self, mark: int) -> list[tuple[float, str]]:
        with self._lock:
            return list(self.lines[mark:])

    def wait_line(self, pattern: str, mark: int, timeout_s: float = 15.0, what: str | None = None) -> str:
        rx = re.compile(pattern)

        def found() -> str | None:
            self.check()
            return next((line for line in self.since(mark) if rx.search(line)), None)

        return wait_until(found, timeout_s=timeout_s, what=what or f"a console line matching {pattern!r}", step_s=0.1)

    def message_count(self) -> int:
        with self._lock:
            return len(self.messages)

    def state_count(self) -> int:
        with self._lock:
            return len(self.state_times)


# --- the relay's log ---------------------------------------------------------------------------------------------

_FRAME = re.compile(r"^\s*(\d+) (ESP→EVSE|EVSE→ESP) (\w+) (.*)$")
_CMD = re.compile(r"^\$([^\\^]*?)(?: :([0-9A-F]{2}))?\^[0-9A-F]{2}\\r$")
_REPLY = re.compile(r"^(\$(?:OK|NK)[^\\^]*?) :([0-9A-F]{2})\^[0-9A-F]{2}\\r$")


def relay_len(unit) -> int:
    return len(unit["relay_log"].read_text(errors="replace"))


def relay_text(unit, start: int = 0) -> str:
    return unit["relay_log"].read_text(errors="replace")[start:]


def exchanges(text: str) -> list[dict]:
    """Nova's commands in `text` (a relay log) in wire order: `{"ms", "body" (no `$`), "seq", "reply"}`. `seq` and
    `reply` come from the reply the relay forwarded (strict mode strips the sequence id from commands and puts it on
    the reply), the oldest unanswered command first; a command nothing answered has `seq` None."""
    out: list[dict] = []
    pending: list[dict] = []
    for line in text.splitlines():
        m = _FRAME.match(line)
        if not m:
            continue
        ms, direction, marker, body = int(m.group(1)), m.group(2), m.group(3), m.group(4)
        if direction == "ESP→EVSE" and marker in ("forwarded", "answered"):
            c = _CMD.match(body)
            if c:
                item = {"ms": ms, "body": c.group(1), "seq": c.group(2), "reply": None}
                out.append(item)
                pending.append(item)
        elif direction == "EVSE→ESP" and marker in ("forwarded", "injected") and body.startswith(("$OK", "$NK")):
            r = _REPLY.match(body)
            if r and pending:
                item = pending.pop(0)
                item["reply"], item["seq"] = r.group(1), item["seq"] or r.group(2)
            elif pending and body.startswith("$NK"):
                pending.pop(0)
        elif marker == "dropped" and direction == "EVSE→ESP" and pending:
            pending.pop(0)
    return out


def bodies(text: str) -> list[str]:
    return [e["body"] for e in exchanges(text)]


class RelayClock:
    """Host `time.monotonic()` against the relay's frame-log milliseconds. `cut 0` logs an event right now, so one
    control call gives a pair of times; the error is the call's round trip (a few ms)."""

    def __init__(self, unit):
        self.unit = unit
        before = time.monotonic()
        assert _control(unit["relay_ctl"], "cut 0") == "ok"
        after = time.monotonic()
        text = relay_text(unit)
        m = None
        for m in re.finditer(r"^\s*(\d+) EVENT link cut for 0s", text, re.M):
            pass
        assert m, "the relay did not log the `cut 0` event"
        self.offset_ms = int(m.group(1)) - (before + after) / 2 * 1000

    def relay_ms(self, host_time: float) -> float:
        return host_time * 1000 + self.offset_ms


# --- the unit ------------------------------------------------------------------------------------------------------

def login(unit, pin: str = TEST_PIN) -> dict:
    status, _, doc = http_request(unit["port"], "POST", "/api/v1/auth/login", headers=JSON,
                                  body=json.dumps({"pin": pin}).encode(), timeout=30)
    assert status == 200, (status, doc)
    unit["auth"] = {"Authorization": f"Bearer {doc['token']}"}
    unit.setdefault("sessions", []).append(unit["auth"])
    return unit["auth"]


def api(unit, method: str, path: str, body=None, *, session: bool = False, timeout: float = 20.0):
    """One request; `session` adds the installer session, logging in again when it has ended (401)."""
    for attempt in (0, 1):
        headers = {**JSON, **(unit["auth"] if session else {})}
        status, _, doc = http_request(unit["port"], method, path, headers=headers,
                                      body=b"" if body is None else json.dumps(body).encode(), timeout=timeout)
        if status == 401 and session and attempt == 0:
            login(unit)
            continue
        return status, doc


def command(unit, text: str, timeout: float = 25.0) -> tuple[int, dict]:
    return api(unit, "POST", COMMAND, {"command": text}, session=True, timeout=timeout)


def toggle(unit, on: bool) -> None:
    status, doc = api(unit, "PUT", TOGGLE, {"rapi_console": on}, session=True)
    assert (status, doc) == (200, {"rapi_console": on}), (status, doc)


def state(unit) -> dict:
    status, _, doc = http_request(unit["port"], "GET", "/api/v1/state")
    assert status == 200, (status, doc)
    return doc


def try_state(unit) -> dict | None:
    """The state document, or None while the unit does not answer 200 (a restart, a cut)."""
    try:
        status, _, doc = http_request(unit["port"], "GET", "/api/v1/state", timeout=10)
    except (OSError, http.client.HTTPException):
        return None
    return doc if status == 200 else None


def link_up(unit) -> bool:
    s = try_state(unit)
    return bool(s) and s["link"] == "up"


def wait_kind(unit, kind: str, timeout_s: float, what: str | None = None) -> dict:
    """Wait for `status.kind == kind` with the link up; the failure names the last status seen."""
    last: list = [None]

    def ready():
        s = try_state(unit)
        if s:
            last[0] = (s["status"], s["link"])
        return s if s and s["status"]["kind"] == kind and s["link"] == "up" else None

    try:
        return wait_until(ready, timeout_s=timeout_s, what=what or f"status {kind}", step_s=1.0)
    except AssertionError as e:
        raise AssertionError(f"{e}; last status and link seen: {last[0]}") from None


def stats(unit) -> dict:
    status, _, doc = http_request(unit["port"], "GET", "/debug/stats", timeout=20)
    assert status == 200, (status, doc)
    return doc


def stats_reset(unit) -> None:
    assert http_request(unit["port"], "POST", "/debug/stats-reset", headers=JSON)[0] == 200


def sim(unit, path: str, method: str = "POST"):
    req = urllib.request.Request(f"http://127.0.0.1:{unit['sim_http']}{path}", method=method,
                                 data=b"" if method == "POST" else None)
    with urllib.request.urlopen(req, timeout=10) as r:
        return json.loads(r.read().decode() or "null")


def plug_and_charge(unit) -> None:
    for path in ("/api/ev/connect", "/api/ev/request_charge"):
        sim(unit, path)


def emu_log(unit) -> str:
    return unit["emu_log"].read_text(errors="replace")


def without_timestamps(text: str) -> str:
    """`text` with the leading time of every console line and the `rapi: <ms>` field removed, so that a search for a
    short secret (`123456`) does not match a millisecond count."""
    return "\n".join(_RAPI_MS.sub("rapi: ", _LINE_MS.sub("", line)) for line in text.splitlines())


def pytest_missing(reason: str) -> None:
    import os
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)
