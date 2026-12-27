"""The controller settings and restart scenarios (changes m3-cable-current-detection 3.3 and
m3-controller-installer-tools 3.4): one client of a chain unit (`test_reset.chain_unit`) with a 9.x controller."""
import base64
import contextlib
import json
import os
import re
import socket
import threading
import time
from pathlib import Path

from nvs_support import TEST_PIN
from test_http import http_request_retry, wait_until
from test_reset import chain_unit
from test_smoke_chain import _control

CONTROLLER = "/api/v1/installer/controller"
RESTART = CONTROLLER + "/restart"
JSON = {"Content-Type": "application/json"}
V9 = ("version D9.0.0.legacy",)

# Every frame Nova writes into the relay; a write of an installer setting is one of WRITE (`$SC n V`, the current of
# the charge, is not).
_FRAME = re.compile(r"ESP→EVSE (?:forwarded|answered|dropped) \$([^\\^]*?)(?: :[0-9A-F]{2})?\^")
_WRITE = re.compile(r"FF [A-Z] [01]|SL [12]|SA -?\d+ -?\d+|S0 [01]|FC|FR|SC \d+(?: M)?")


class Unit:
    def __init__(self, raw: dict):
        self.raw = raw
        self.port, self.host, self.auth = raw["port"], raw["host"], raw["auth"]

    # ---- HTTP -----------------------------------------------------------------------------------------------
    def call(self, method: str, path: str, body: dict | None = None, *, auth: bool = True, timeout: float = 30):
        """(status, error code or document) of one request on a connection of its own."""
        status, _, doc = http_request_retry(
            self.port, method, path, host=self.host, timeout=timeout,
            headers={**(JSON if method != "GET" else {}), **(self.auth if auth else {})},
            body=b"" if body is None else json.dumps(body).encode())
        if isinstance(doc, dict) and "error" in doc:
            return status, doc["error"]["code"], doc["error"]
        return status, None, doc

    def get(self, resource: str = "", **kw) -> dict:
        status, code, doc = self.call("GET", CONTROLLER + resource, **kw)
        assert status == 200, (status, code, doc)
        return doc

    def put(self, body: dict, resource: str = "", **kw):
        return self.call("PUT", CONTROLLER + resource, body, **kw)

    def restart(self, timeout: float = 45, **kw):
        return self.call("POST", RESTART, {}, timeout=timeout, **kw)

    def state(self) -> dict:
        status, _, doc = http_request_retry(self.port, "GET", "/api/v1/state", host=self.host, timeout=15)
        assert status == 200, (status, doc)
        return doc

    def stats(self) -> dict:
        status, _, doc = http_request_retry(self.port, "GET", "/debug/stats", host=self.host, timeout=15,
                                            headers=self.auth)
        assert status == 200, (status, doc)
        return doc

    def mode(self, mode: str) -> None:
        status, code, doc = self.call("POST", "/api/v1/commands/mode", {"mode": mode}, auth=False)
        assert status == 200, (status, code, doc)

    # ---- the controller -------------------------------------------------------------------------------------
    def relay(self, line: str) -> None:
        reply = _control(self.raw["relay_ctl"], line)
        assert reply == "ok", (line, reply)

    def relay_state(self) -> dict:
        reply = _control(self.raw["relay_ctl"], "state")
        assert reply.startswith("ok "), reply
        return dict(kv.split("=", 1) for kv in reply[3:].split())

    def mark(self) -> int:
        return len(self.raw["relay_log"].read_text(errors="replace"))

    def relay_log(self, start: int = 0) -> str:
        return self.raw["relay_log"].read_text(errors="replace")[start:]

    def frames(self, start: int) -> list[str]:
        return _FRAME.findall(self.relay_log(start))

    def writes(self, start: int) -> list[str]:
        return [f for f in self.frames(start) if _WRITE.fullmatch(f)]

    def console(self, start: int = 0) -> str:
        return self.raw["emu_log"].read_text(errors="replace")[start:]

    def console_mark(self) -> int:
        return len(self.console())

    def wait_frame(self, start: int, body: str, timeout_s: float = 15) -> None:
        wait_until(lambda: body in self.frames(start), timeout_s=timeout_s, what=f"${body}", step_s=0.02)

    # ---- waits ----------------------------------------------------------------------------------------------
    def wait_lock_released(self, timeout_s: float = 90) -> None:
        wait_until(lambda: self.relay_state()["locked"] == "0", timeout_s=timeout_s, what="the boot lock released",
                   step_s=0.5)

    def wait_controller(self, evse_state: str, timeout_s: float = 40) -> None:
        """The state the controller reports, and Nova's state read after it."""
        wait_until(lambda: self.relay_state()["evse_state"] == evse_state, timeout_s=timeout_s,
                   what=f"the controller in {evse_state}", step_s=0.2)
        fault = int(evse_state, 16)

        def seen():
            s = self.state()
            if s["link"] != "up":
                return False
            if 0x04 <= fault <= 0x11:
                return s["status"] == {"kind": "fault", "paused_by": None, "fault_state": fault}
            return s["status"]["kind"] not in ("fault", "unknown")
        wait_until(seen, timeout_s=timeout_s, what=f"Nova showing the controller in {evse_state}", step_s=0.3)

    def settle(self, what: str = "the unit at rest", timeout_s: float = 60) -> None:
        """Link up, no installer command running: a GET-judged write is accepted again."""
        wait_until(lambda: self.state()["link"] == "up", timeout_s=timeout_s, what=what, step_s=0.3)

    def sim(self, action: str) -> None:
        from test_reset import _sim
        _sim(self.raw["sim_http"], "POST", f"/api/ev/{action}")

    def unplug(self) -> None:
        self.sim("disconnect")
        wait_until(lambda: self.state()["status"]["kind"] in ("disconnected", "paused"), timeout_s=40,
                   what="no vehicle", step_s=0.3)

    def plug(self) -> None:
        self.sim("connect")
        self.sim("request_charge")


class Background:
    """One request on a thread, with when it was answered."""

    def __init__(self, fn):
        self.result, self.error = None, None
        self.started = time.monotonic()
        self.elapsed = None

        def run():
            try:
                self.result = fn()
            except Exception as e:  # noqa: BLE001 - re-raised by join()
                self.error = e
            self.elapsed = time.monotonic() - self.started
        self.thread = threading.Thread(target=run, daemon=True)
        self.thread.start()

    def join(self, timeout: float = 60):
        self.thread.join(timeout)
        assert not self.thread.is_alive(), "no answer"
        if self.error:
            raise self.error
        return self.result


@contextlib.contextmanager
def controller_unit(name: str, **kw):
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / name
    kw.setdefault("relay_setup", V9)
    kw.setdefault("emu_timeout", "900s")
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), workdir, **kw) as raw:
        yield Unit(raw)


def figures(unit: Unit, what: str) -> dict:
    """Stack high-water marks, lowest free heap and the worst gaps, printed."""
    s = unit.stats()
    stack = s["stack"]
    out = {"main_used": stack["main_used"], "main_total": stack["main_total"], "core1_used": stack.get("control_used"),
           "core1_total": stack.get("control_total"), "min_free": s["heap"]["min_free"],
           "slots_run_worst_us": s["control"]["slots_run_worst_us"], **s["rapi"]}
    print(f"figures {what}: {json.dumps(out)}")
    return out


# ---- requests left open ------------------------------------------------------------------------------------------
def send_and_hold(unit: Unit, path: str, body: bytes = b"{}") -> socket.socket:
    """An installer POST sent on a socket the caller keeps (or closes without ever reading)."""
    s = socket.create_connection(("127.0.0.1", unit.port), timeout=30)
    s.sendall((f"POST {path} HTTP/1.1\r\nHost: {unit.host}\r\nContent-Type: application/json\r\n"
               f"Authorization: {unit.auth['Authorization']}\r\nContent-Length: {len(body)}\r\n\r\n").encode() + body)
    return s


def upload_refusal(unit: Unit, image: Path, query: str = "") -> bytes:
    """The head of an upload and its first 4 KiB: the answer to it."""
    pin = base64.b64encode(TEST_PIN.encode()).decode()
    size = image.stat().st_size
    with socket.create_connection(("127.0.0.1", unit.port), timeout=30) as s:
        s.sendall((f"POST /api/v1/installer/firmware{query} HTTP/1.1\r\nHost: {unit.host}\r\n"
                   f"Authorization: {unit.auth['Authorization']}\r\nNova-Installer-Pin: {pin}\r\n"
                   f"Content-Type: application/octet-stream\r\nContent-Length: {size}\r\n\r\n").encode())
        s.sendall(image.read_bytes()[:4096])
        data = b""
        while b'"code"' not in data:
            chunk = s.recv(4096)
            if not chunk:
                break
            data += chunk
        return data
