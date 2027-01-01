"""L2: the HTTP server of firmware/esp32 (change m1-firmware-integration, task 5.1, design D12, D10; spec
`http-server` "Slow peers are cut off", m1-api-v1 spec `api-guard` "Host allow-list" and "Body size"), on `nvs`
images booted in esp-emu alone (no relay, no simulator, so the control core reports `link: down`).

How the host reaches the firmware: `esp-emu --net user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:<port>-:80`
(docs/guides/NETWORKING.md). A connection to the host port is carried into the guest on port 80 through the
firmware's station (10.0.2.2) or, when the firmware runs its own access point and the emulator has joined it
(`--wifi-fw-ap-password`), through that access point: "a new hostfwd connection goes through the firmware's AP
while that path is up". The Host header is therefore set by the test (`10.0.2.2`, `192.168.4.1`, a name), not the
`127.0.0.1:<port>` the host used.

What this proves is the emulated chain only (esp-emu's network and Wi-Fi model, a Python client): the real radio,
a phone's DHCP client, router behaviour and the timing of real TCP stacks are not hardware-verified (L3, tasks
9.2 and 9.5). esp-emu has one emulated station, so the 4-lease cap of the access point's DHCP server is not
exercised here (5 clients cannot be made); the radio's 4-client cap and the 4 leases are the same constant in the
source (`wifi::AP_MAX_CLIENTS`, `ap_dhcp::LEASES`).

Not covered here, by design: the write bound (`http_socket.rs`, `api::write_bound`: 2 s for a response's first
kilobyte, 4 s for each further one, 30 s in all): esp-emu's user network buffers hundreds of KB a client has not read, so a reader that stops never
blocks the guest's writes here; the WebSocket tests make Nova write fast enough to fill those buffers
(test_events.py), the largest asset shows the per-kilobyte re-arm on esp-emu's slow link (test_assets.py), the
rest is L1 and L3 (a real zero-window peer). The four WebSocket clients are in test_events.py.

Switched on by NOVA_L2_HTTP=1 (ci-run.sh sets it for `nova` images), esp32s3 only (on the classic chip esp-emu
1.5.0 never returns from `WifiController::new`). Logs in `artifacts/http/`.
"""
import http.client
import json
import os
import re
import shutil
import socket
import subprocess
import time
from pathlib import Path

import pytest

from nvs_support import copy_with_nvs, nova_nvs_image
import nvs_support as nv
from ports import free_port as _free_port

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

HOSTNAME = "nova-l2"
STATION = "10.0.2.2"  # esp-emu gives its firmware the .2 of net=10.0.2.0/24
AP_ADDRESS = "192.168.4.1"
DEFAULT_AP_PSK = "openevse"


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
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "http"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


class Emu:
    """esp-emu running `flash` with `hostfwd` from a free host port to the guest's port 80."""

    def __init__(self, chip: str, flash: Path, log: Path, *, ap_password: str | None = None, timeout_s: int = 240,
                 control: bool = False, extra_net: str = "", prefix: tuple[str, ...] = ()):
        self.port = _free_port()
        # `--control-tcp`: flash reads of the running machine (`read_region`).
        self.control_port = _free_port() if control else None
        self.log = log
        net = f"user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:{self.port}-:80{extra_net}"
        # `prefix`: a command that replaces itself with esp-emu.
        cmd = [*prefix, "esp-emu", "--chip", chip, "--firmware", str(flash), "--net", net, "--timeout", f"{timeout_s}s"]
        if ap_password is not None:
            cmd += ["--wifi-fw-ap-password", ap_password]
        if self.control_port is not None:
            cmd += ["--control-tcp", f"127.0.0.1:{self.control_port}"]
        self._out = log.open("wb")
        self.proc = subprocess.Popen(cmd, stdout=self._out, stderr=subprocess.STDOUT,
                                     env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})

    def read_region(self, offset: int, length: int, out: Path) -> bytes:
        """The flash bytes the running firmware sees (esp-emu `read-region` over `--control-tcp`)."""
        assert self.control_port is not None, "started without control=True"
        with socket.create_connection(("127.0.0.1", self.control_port), timeout=30) as s:
            s.sendall(f"read-region {offset:#x} {length:#x} {out}\n".encode())
            s.shutdown(socket.SHUT_WR)
            reply = b""
            while chunk := s.recv(256):
                reply += chunk
        assert reply.strip() == b"ok", f"read-region answered {reply!r}"
        return out.read_bytes()

    def stop(self) -> str:
        self.proc.kill()
        self.proc.wait()
        self._out.close()
        return self.log.read_text(errors="replace")


def http_request(port: int, method: str, path: str, *, host: str | list[str] | None = STATION,
                 headers: dict[str, str] | None = None, body: bytes = b"", timeout: float = 10.0):
    """One request on its own connection; `host` None sends no Host header, a list sends one per entry.
    Returns (status, headers, parsed JSON body or None: picoserve's own refusals are plain text)."""
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=timeout)
    try:
        conn.putrequest(method, path, skip_host=True, skip_accept_encoding=True)
        for h in ([] if host is None else [host] if isinstance(host, str) else host):
            conn.putheader("Host", h)
        for k, v in (headers or {}).items():
            conn.putheader(k, v)
        if body or method == "POST":
            conn.putheader("Content-Length", str(len(body)))
        conn.endheaders(body)
        response = conn.getresponse()
        raw = response.read()
        is_json = response.getheader("Content-Type", "").startswith("application/json")
        return response.status, dict(response.getheaders()), (json.loads(raw) if raw and is_json else None)
    finally:
        conn.close()


def http_request_retry(port: int, *args, **kwargs):
    """`http_request`, retried for up to 10 s while the connection is refused or reset: the access point's two
    connection tasks may still be closing the previous connection (a SYN with no listener is answered with RST;
    browsers retry, design D12)."""
    deadline = time.monotonic() + 10
    while True:
        try:
            return http_request(port, *args, **kwargs)
        except (ConnectionError, http.client.RemoteDisconnected):
            if time.monotonic() > deadline:
                raise
            time.sleep(0.5)


def wait_until(check, *, timeout_s: float, what: str, step_s: float = 1.0):
    """Poll `check` (returns a truthy value when ready; exceptions count as not ready)."""
    deadline = time.monotonic() + timeout_s
    last = None
    while time.monotonic() < deadline:
        try:
            result = check()
            if result:
                return result
        except (OSError, http.client.HTTPException, json.JSONDecodeError) as e:
            last = e
        time.sleep(step_s)
    raise AssertionError(f"{what} not ready after {timeout_s} s (last error: {last!r})")


def _info_ok(port: int, host: str):
    status, _, doc = http_request(port, "GET", "/api/v1/info", host=host, timeout=5)
    return doc if status == 200 else None


@pytest.fixture(scope="module")
def station_unit(image, chip, workdir):
    """A commissioned-or-not unit that joins esp-emu's access point, hostname `nova-l2`, up and answering."""
    nvs = nova_nvs_image(workdir, "station", ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""])
    flash = copy_with_nvs(image, workdir, "station", nvs)
    emu = Emu(chip, flash, workdir / "station.log")
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=90, what="HTTP on the station address")
        yield emu
    finally:
        emu.stop()


# --- the two read routes --------------------------------------------------------------------------------------

def test_scenario_info_and_state_answer_on_the_station_address(station_unit):
    """`/api/v1/info` and `/api/v1/state` answer 200 under the station's own address, under `<hostname>.local`
    and under the bare hostname, with the contract's JSON, `no-store`, and no Retry-After."""
    port = station_unit.port
    for host in (STATION, f"{STATION}:80", HOSTNAME, f"{HOSTNAME}.local", f"{HOSTNAME.upper()}.LOCAL"):
        status, headers, info = http_request(port, "GET", "/api/v1/info", host=host)
        assert status == 200, (host, status, info)
        assert headers["Content-Type"] == "application/json"
        assert headers["Cache-Control"] == "no-store"
        assert info["api_version"] == "1.1" and info["hostname"] == HOSTNAME
        # No controller answers here, so no `$GV` strings (m1-web-ui task 3.1); the station is joined to esp-emu's
        # network (SSID, address, signal), the access point is down.
        assert info["controller"] is None, info
        station = info["network"]["station"]
        assert info["network"]["access_point"] is None, info
        assert station["ssid"] == "myssid" and station["ipv4"] == STATION, info
        assert -127 <= station["rssi_dbm"] <= 0, info
        # No join since boot (m1-setup-network 1.6): `join` is present and null.
        assert set(info["network"]) == {"station", "access_point", "join"}, info
        assert info["network"]["join"] is None, info
        assert re.fullmatch(r"[0-9a-f]{12}", info["device_id"]), info
        assert info["firmware_version"] and info["build"], info

    def state():
        status, _, doc = http_request(port, "GET", "/api/v1/state", host=STATION)
        return doc if status == 200 else None  # 503 `busy` until core 1 publishes its first snapshot

    doc = wait_until(state, timeout_s=30, what="the first state snapshot")
    # No relay and no controller here: the link never comes up (down, or syncing while it retries), nothing is
    # permitted, the status is unknown.
    assert doc["link"] in ("down", "syncing") and doc["status"]["kind"] == "unknown", doc
    assert doc["limits"]["permitted_ma"] == 0 and doc["mode"] in ("normal", "off"), doc
    assert doc["installer"]["pin_status"] == "claimed" and doc["installer"]["commissioned"] is False, doc
    assert doc["clock"]["state"] == "unset", doc
    assert "ap_password_default" in doc["warnings"], doc
    # The revisions of the installer resources (m1-web-ui A10): counters from 0 at boot, nothing changed since.
    assert doc["installer"]["limits_rev"] == 0 and doc["installer"]["system_rev"] == 0, doc


def test_scenario_unknown_route_404_and_wrong_method_405(station_unit):
    """Every API route is wired (restart and factory reset since task 5.7: on this claimed unit, without a session,
    they are 401 `unauthorized`, not 404). An unknown path is 404 and a known path with a wrong method 405, as in `api::route`."""
    port = station_unit.port
    for path in ("/api/v1/installer/restart", "/api/v1/installer/factory-reset"):
        status, _, doc = http_request(port, "POST", path, headers={"Content-Type": "application/json"}, body=b"{}")
        assert (status, doc["error"]["code"]) == (401, "unauthorized"), (path, status, doc)
    status, _, doc = http_request(port, "GET", "/nope")
    assert (status, doc["error"]["code"]) == (404, "not_found")
    status, _, doc = http_request(port, "POST", "/api/v1/state", headers={"Content-Type": "application/json"},
                                  body=b"{}")
    assert (status, doc["error"]["code"]) == (405, "method_not_allowed")
    status, _, doc = http_request(port, "DELETE", "/api/v1/state")
    assert (status, doc["error"]["code"]) == (405, "method_not_allowed")


# --- Host and Origin ------------------------------------------------------------------------------------------

def test_scenario_foreign_host_is_refused(station_unit):
    """A Host that is not the unit's address or name gets 403 `origin_rejected`, whatever the path or method,
    and the reply carries no Retry-After. Also: a rebinding name, another LAN address, a missing Host, two Hosts
    (ambiguous: refused, never first-wins), a foreign Origin, two Origins."""
    port = station_unit.port
    refused = [
        dict(host="evil.example"),
        dict(host="10.0.2.99"),
        dict(host="127.0.0.1:18080"),  # what the host really used: not an address of the unit
        dict(host=f"{HOSTNAME}.evil.example"),
        dict(host=None),
        dict(host=[STATION, "evil.example"]),
        dict(host=["evil.example", STATION]),
        dict(host=STATION, headers={"Origin": "http://evil.example"}),
        dict(host=STATION, headers={"Origin": "null"}),
    ]
    for case in refused:
        for path in ("/api/v1/info", "/api/v1/state", "/nope"):
            status, headers, doc = http_request(port, "GET", path, **case)
            assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (case, path, status, doc)
            assert "Retry-After" not in headers

    # An allowed Origin passes; two Origins, even both allowed, are ambiguous and refused.
    status, _, _ = http_request(port, "GET", "/api/v1/info", headers={"Origin": f"http://{STATION}"})
    assert status == 200
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    conn.putrequest("GET", "/api/v1/info", skip_host=True, skip_accept_encoding=True)
    conn.putheader("Host", STATION)
    conn.putheader("Origin", f"http://{STATION}")
    conn.putheader("Origin", f"http://{STATION}")
    conn.endheaders()
    response = conn.getresponse()
    assert response.status == 403
    conn.close()


# --- request size ---------------------------------------------------------------------------------------------

def test_scenario_oversized_body_is_refused(station_unit):
    """A 2000-byte body gets 413 `body_too_large`; one byte over the limit too; exactly 1024 bytes passes the
    size check (the pause is applied, 200); the refusal comes after 403, 404 and 405
    (design D4 precedence); the connection stays usable afterwards."""
    port = station_unit.port
    json_ct = {"Content-Type": "application/json"}
    path = "/api/v1/commands/pause"
    for size in (2000, 1025, 1024 * 20):
        status, _, doc = http_request(port, "POST", path, headers=json_ct, body=b" " * size)
        assert (status, doc["error"]["code"]) == (413, "body_too_large"), (size, status, doc)
    status, _, doc = http_request(port, "POST", path, headers=json_ct, body=b"{}" + b" " * 1022)
    assert status != 413, doc
    # Precedence: wrong Host first, then unknown path, then wrong method, then the size.
    status, _, doc = http_request(port, "POST", path, host="evil.example", headers=json_ct, body=b" " * 2000)
    assert (status, doc["error"]["code"]) == (403, "origin_rejected")
    status, _, doc = http_request(port, "POST", "/nope", headers=json_ct, body=b" " * 2000)
    assert (status, doc["error"]["code"]) == (404, "not_found")
    status, _, doc = http_request(port, "POST", "/api/v1/state", headers=json_ct, body=b" " * 2000)
    assert (status, doc["error"]["code"]) == (405, "method_not_allowed")
    assert _info_ok(port, STATION), "the server stopped answering after the oversized bodies"


def test_scenario_request_headers_over_the_buffer(station_unit):
    """Headers that do not fit the 2048-byte request buffer end the request without a panic or a hang, and the
    server answers the next one (picoserve closes that connection; no status is promised)."""
    port = station_unit.port
    try:
        status, _, _ = http_request(port, "GET", "/api/v1/info", headers={"X-Pad": "a" * 4000}, timeout=10)
        assert status in (400, 413, 431, 403)
    except (OSError, http.client.HTTPException):
        pass  # closed without an answer is allowed
    assert _info_ok(port, STATION), "the server stopped answering after an oversized header"
    # A long Host or Origin is a 403, a long path a 404, a long Authorization (on a route that reads it) a 401.
    status, _, doc = http_request(port, "GET", "/api/v1/info", host="a" * 100)
    assert (status, doc["error"]["code"]) == (403, "origin_rejected")
    status, _, doc = http_request(port, "GET", "/api/v1/" + "x" * 100)
    assert (status, doc["error"]["code"]) == (404, "not_found")


# --- the access point's address, body framing ----------------------------------------------------------------

def test_scenario_station_only_unit_refuses_the_access_point_address(station_unit):
    """With a station-only radio (the fixture joined its network, the provisioning access point is off) the
    access point's own address is not one of the unit's: `Host: 192.168.4.1`, and an Origin of it, get 403, so a
    page served from a host that holds 192.168.4.1 on the LAN cannot pass the guard (task 5.1 safety review).
    The same Host is accepted over the access point (test_scenario_phone_on_the_provisioning_access_point)."""
    port = station_unit.port
    for case in (dict(host=AP_ADDRESS), dict(host=f"{AP_ADDRESS}:80"),
                 dict(host=STATION, headers={"Origin": f"http://{AP_ADDRESS}"})):
        status, _, doc = http_request(port, "GET", "/api/v1/info", **case)
        assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (case, status, doc)
    assert _info_ok(port, STATION)


def raw_exchange(port: int, data: bytes, *, read_s: float = 8.0, shutdown_write: bool = False) -> bytes:
    """Send `data` on a fresh connection, return everything the server sends until it closes (or `read_s`)."""
    sock = socket.create_connection(("127.0.0.1", port), timeout=5)
    try:
        sock.sendall(data)
        if shutdown_write:
            sock.shutdown(socket.SHUT_WR)
        received = b""
        started = time.monotonic()
        sock.settimeout(0.5)
        while time.monotonic() - started < read_s:
            try:
                chunk = sock.recv(4096)
            except socket.timeout:
                continue
            except OSError:
                break
            if not chunk:
                break
            received += chunk
        return received
    finally:
        sock.close()


SMUGGLED = f"GET /api/v1/info HTTP/1.1\r\nHost: {STATION}\r\n\r\n"


def test_scenario_untrusted_body_framing_is_answered_400_and_closed(station_unit):
    """A request with a Transfer-Encoding header, a repeated Content-Length, one that is not all digits or one
    that does not fit a 32-bit size (picoserve reads it as 0) is answered 400 `invalid_body` and the connection is closed: the bytes after its head (a second request,
    here) are never read as a request, so exactly one answer comes back. A foreign Host still gets 403 first
    (design D4), and the server goes on serving."""
    port = station_unit.port
    framings = [
        "Transfer-Encoding: chunked\r\n",
        "Transfer-Encoding: identity\r\nContent-Length: 0\r\n",
        "Content-Length: 0\r\nContent-Length: 0\r\n",
        "Content-Length: 5\r\nContent-Length: 7\r\n",
        "Content-Length: abc\r\n",
        "Content-Length: +5\r\n",
        "Content-Length: 0x5\r\n",
        "Content-Length: \r\n",
        "Content-Length: 99999999999\r\n",  # does not fit a 32-bit usize: picoserve would take it as 0
        "Content-Length: 4294967296\r\n",
        "Content-Length: 18446744073709551616\r\n",
    ]
    for framing in framings:
        for host, code, status in ((STATION, "invalid_body", 400), ("evil.example", "origin_rejected", 403)):
            request = f"GET /api/v1/info HTTP/1.1\r\nHost: {host}\r\n{framing}\r\n0\r\n\r\n{SMUGGLED}"
            answer = raw_exchange(port, request.encode())
            assert answer.count(b"HTTP/1.1 ") == 1, (framing, host, answer)
            assert answer.startswith(f"HTTP/1.1 {status}".encode()) and code.encode() in answer, (framing, host, answer)
    assert _info_ok(port, STATION)


def test_scenario_truncated_body_follows_the_guard(station_unit):
    """A body shorter than its Content-Length (the peer half-closes) is 400 `invalid_body` for an allowed Host
    and 403 for a foreign one: the Host and Origin guard comes before the body is judged (design D4)."""
    port = station_unit.port
    for host, status in ((STATION, 400), ("evil.example", 403)):
        request = (f"POST /api/v1/commands/pause HTTP/1.1\r\nHost: {host}\r\nContent-Type: application/json\r\n"
                   f"Content-Length: 100\r\n\r\n" + "{}" * 5)
        answer = raw_exchange(port, request.encode(), shutdown_write=True)
        assert answer.startswith(f"HTTP/1.1 {status}".encode()), (host, answer)
    assert _info_ok(port, STATION)


def test_scenario_content_length_of_four_gigabytes(station_unit):
    """`Content-Length: 4294967295` (the largest a 32-bit usize holds) with a few bytes sent: picoserve adds the
    length to its read position without a check, which overflows only where overflow checks are on; the firmware
    is always built `release` (build.sh, `overflow-checks = false`), so it wraps. The connection ends within the
    read timeout (5 s) without a crash and the server answers the next request."""
    port = station_unit.port
    request = (f"POST /api/v1/commands/pause HTTP/1.1\r\nHost: {STATION}\r\nContent-Type: application/json\r\n"
               f"Content-Length: 4294967295\r\n\r\n" + "{}" * 5)
    started = time.monotonic()
    raw_exchange(port, request.encode(), read_s=12)
    assert time.monotonic() - started < 10, "the connection was held past the read timeout"
    wait_until(lambda: _info_ok(port, STATION), timeout_s=20, what="an answer after Content-Length 4294967295")


# --- time bounds ----------------------------------------------------------------------------------------------

def _closed_after(sock: socket.socket, limit_s: float) -> float | None:
    """Seconds until the peer closes `sock` (EOF or reset), None if it is still open after `limit_s`."""
    started = time.monotonic()
    sock.settimeout(0.5)
    while time.monotonic() - started < limit_s:
        try:
            if sock.recv(4096) == b"":
                return time.monotonic() - started
        except socket.timeout:
            continue
        except OSError:
            return time.monotonic() - started
    return None


def test_scenario_idle_and_slow_connections_are_cut_off(station_unit):
    """Spec "Slow peers are cut off" (5 s, 1 s, 5 s): a connection that sends nothing is closed after about 5 s
    (start of request); a request that arrives one header byte per second is closed about 5 s after it began (read
    timeout); a kept-alive connection that sends no second request is closed after about 1 s. esp-emu runs near
    real time, so the bounds have a margin of 2.5 s. Every connection at once: the next test."""
    port = station_unit.port

    idle = socket.create_connection(("127.0.0.1", port), timeout=5)
    waited = _closed_after(idle, 12)
    idle.close()
    assert waited is not None and 4.0 <= waited <= 7.5, f"idle connection closed after {waited}"

    drip = socket.create_connection(("127.0.0.1", port), timeout=5)
    started = time.monotonic()
    drip.sendall(b"GET /api/v1/info HTTP/1.1\r\n")
    cut = None
    while time.monotonic() - started < 14:
        try:
            drip.sendall(b"X")
        except OSError:
            cut = time.monotonic() - started
            break
        closed = _closed_after(drip, 1.0)
        if closed is not None:
            cut = time.monotonic() - started
            break
    drip.close()
    assert cut is not None and 3.5 <= cut <= 8.5, f"slow request cut after {cut}"

    keep = socket.create_connection(("127.0.0.1", port), timeout=5)
    keep.sendall(f"GET /api/v1/info HTTP/1.1\r\nHost: {STATION}\r\n\r\n".encode())
    first = keep.recv(4096)
    assert first.startswith(b"HTTP/1.1 200"), first
    waited = _closed_after(keep, 6)
    keep.close()
    assert waited is not None and 0.5 <= waited <= 3.5, f"kept-alive idle connection closed after {waited}"

STA_HTTP_TASKS = 7  # net::STA_HTTP_TASKS


def _held_connection(port: int) -> socket.socket:
    """A connection a guest task holds: one whole keep-alive request answered on it (so its SYN reached the guest,
    however late esp-emu forwarded it), then the first bytes of a second request, sent at once (within the 1 s
    persistent start timeout), which start the 5 s request read timeout."""
    s = socket.create_connection(("127.0.0.1", port), timeout=5)
    s.sendall(f"GET /api/v1/info HTTP/1.1\r\nHost: {STATION}\r\n\r\n".encode())
    answer = b""
    while b"\r\n\r\n" not in answer:
        chunk = s.recv(4096)
        assert chunk, f"closed before the first answer: {answer!r}"
        answer += chunk
    head, body = answer.split(b"\r\n\r\n", 1)
    assert head.startswith(b"HTTP/1.1 200"), head
    length = int(re.search(rb"(?im)^content-length:\s*(\d+)", head).group(1))
    while len(body) < length:
        chunk = s.recv(4096)
        assert chunk, "closed inside the first answer"
        body += chunk
    s.sendall(b"GET /api/v1/info HTTP/1.1\r\nHost: ")
    s.setblocking(False)
    return s


def test_scenario_slowloris_on_every_connection(station_unit):
    """Spec `http-server` "Slowloris on every connection" (task 5.10): every station connection (7) is opened,
    answered one request (so a guest task holds it) and sent the start of a second one, then one header byte per
    second. Each one is closed by the 5 s request read timeout (picoserve then aborts it): measured on the host from
    the second request's first bytes to the close seen, at 0.1 s resolution, between 4.5 s and 6.5 s: the spec's
    5 s is the guest's timer, and what the host measures adds the emulated clock's drift under load and the time
    the close takes to reach the host socket (measured 5.0 s in 10 runs), so 1.5 s of margin over the spec's figure
    keeps the test from failing on host timing while a cut that waited for anything else (a second timeout, a
    connection task freed by another's close) still fails it. All 7 are held at once (the last one's slowloris
    starts before the first one is closed). Measuring from the answered request, not from the host's connect:
    esp-emu's user network accepts the host's connect at once but loses some SYNs into the guest and retries them
    1 s and 3 s later, which added that delay to a measure from the connect (lifetimes of 6.1 to 8.3 s, 2 of 10
    runs failed; a real network's bursts: L3). A pause sent afterwards is answered 200."""
    port = station_unit.port
    # Earlier connections are gone: picoserve's graceful close waits up to 5 s for the client, then 4 s to flush.
    time.sleep(10)
    opened: dict[socket.socket, float] = {}
    closed: dict[socket.socket, float] = {}
    try:
        for _ in range(STA_HTTP_TASKS):
            s = _held_connection(port)
            opened[s] = time.monotonic()
        next_byte = min(opened.values()) + 1.0
        while len(closed) < len(opened) and time.monotonic() - min(opened.values()) < 15:
            for s in opened.keys() - closed.keys():
                try:
                    if s.recv(4096) == b"":
                        closed[s] = time.monotonic()
                except BlockingIOError:
                    pass
                except OSError:
                    closed[s] = time.monotonic()
            if time.monotonic() >= next_byte:
                next_byte += 1.0
                for s in opened.keys() - closed.keys():
                    try:
                        s.send(b"1")
                    except OSError:
                        pass  # seen by the next recv
            time.sleep(0.1)
    finally:
        for s in opened:
            s.close()
    lifetimes = [round(closed[s] - t, 1) for s, t in opened.items() if s in closed]
    print(f"slowloris connections closed after {lifetimes} s")
    assert len(lifetimes) == STA_HTTP_TASKS, f"only {len(lifetimes)} of {STA_HTTP_TASKS} closed: {lifetimes}"
    assert all(4.5 <= t <= 6.5 for t in lifetimes), lifetimes
    assert max(opened.values()) < min(closed.values()), "the 7 connections were not all held at once"
    status, _, doc = http_request_retry(port, "POST", "/api/v1/commands/pause", headers={"Content-Type":
                                        "application/json"}, body=b"{}")
    assert status == 200, (status, doc)


# --- the access point -----------------------------------------------------------------------------------------

def test_scenario_phone_on_the_provisioning_access_point(image, chip, workdir):
    """A unit with no stored network runs its WPA2 access point; esp-emu's station joins it (the password in
    force, `openevse`), takes a lease from the firmware's DHCP server and a request forwarded through that link
    is answered: `/api/v1/info` and `/api/v1/state` under the access point's address, 403 under the station
    address (the access point has none of that network) and under a foreign name. The firmware's own log shows the
    client joined, the DHCP server's range of 4, and `NET ap_clients=1`."""
    flash = copy_with_nvs(image, workdir, "ap", b"\xFF" * nv.nvs_row()[1])
    emu = Emu(chip, flash, workdir / "ap.log", ap_password=DEFAULT_AP_PSK, timeout_s=180)
    try:
        info = wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        assert re.fullmatch(r"nova-[0-9a-f]{6}", info["hostname"]), info
        assert DEFAULT_AP_PSK not in json.dumps(info), "the access point password is in /api/v1/info"
        status, _, doc = http_request_retry(emu.port, "GET", "/api/v1/info", host=f"{info['hostname']}.local")
        assert status == 200, doc
        status, _, doc = wait_until(
            lambda: (lambda r: r if r[0] == 200 else None)(http_request_retry(emu.port, "GET", "/api/v1/state", host=AP_ADDRESS)),
            timeout_s=30, what="state over the access point")
        assert doc["link"] in ("down", "syncing") and "ap_password_default" in doc["warnings"], doc
        assert DEFAULT_AP_PSK not in json.dumps(doc), "the access point password is in /api/v1/state"
        status, _, doc = http_request_retry(emu.port, "GET", "/api/v1/info", host=STATION)
        assert (status, doc["error"]["code"]) == (403, "origin_rejected")
        status, _, doc = http_request_retry(emu.port, "GET", "/api/v1/info", host="evil.example")
        assert (status, doc["error"]["code"]) == (403, "origin_rejected")
        # Let the periodic log line (every 10 s) report the client count.
        time.sleep(12)
    finally:
        text = emu.stop()
    assert "ap_dhcp: serving 192.168.4.2-192.168.4.5 (4 leases)" in text
    assert re.search(r"wifi: AP client joined \(1 associated\)", text), "no AP client joined"
    assert "NET ap_clients=1" in text, "the wifi task's AP client count is not shared"
    assert DEFAULT_AP_PSK not in "\n".join(l for l in text.splitlines() if "nova_esp32" in l), "password in the log"
