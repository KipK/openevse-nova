"""L2: the embedded UI assets of firmware/esp32 (change m1-firmware-integration, task 5.9, design D12; spec
`http-server` "Embedded UI assets carry security and cache headers": scenarios "UI shell", "Revalidation" and
"Rebinding host on the UI"), on an `nvs` image booted in esp-emu alone, reached through `hostfwd` exactly as in
`test_http.py` (same Host header handling, same limits: emulated network and a Python client, not a browser or a
real radio).

What is checked is the wire: status, `Content-Encoding`, `Content-Security-Policy`, `Cache-Control`, `ETag`
(a hash of the bytes served), the gzip body equal to `firmware/esp32/ui/index.html`, 304 with no body and the
connection still usable after it, and the 403 of a foreign Host before anything is looked up. A browser's
rendering, its cache and its own CSP enforcement are not exercised (L3, task 9.x, with the real UI).

Switched on by NOVA_L2_HTTP=1 like `test_http.py`, esp32s3 only. Logs in `artifacts/assets/`.
"""
import gzip
import http.client
import os
import shutil
import socket
import time
from pathlib import Path

import pytest

from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import (  # noqa: F401  (fixtures are used by name)
    HOSTNAME,
    STATION,
    AP_ADDRESS,
    Emu,
    _info_ok,
    chip,
    http_request,
    image,
    wait_until,
)

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

UI_DIR = Path(__file__).resolve().parents[2] / "firmware" / "esp32" / "ui"
CSP = "script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'"


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "assets"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


@pytest.fixture(scope="module")
def unit(image, chip, workdir):
    nvs = nova_nvs_image(workdir, "assets", ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""])
    flash = copy_with_nvs(image, workdir, "assets", nvs)
    emu = Emu(chip, flash, workdir / "assets.log")
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=90, what="HTTP on the station address")
        yield emu
    finally:
        emu.stop()


def fnv1a64(data: bytes) -> str:
    h = 0xCBF29CE484222325
    for b in data:
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return f"{h:016x}"


def fetch(port: int, method: str, path: str, *, host: str | None = STATION, headers: dict[str, str] | None = None,
          conn: http.client.HTTPConnection | None = None):
    """One request; returns (status, headers with lower-case names, raw body). Nothing is decoded, so the body of
    an asset is the gzip stream as sent. `conn` reuses a connection (keep-alive checks)."""
    own = conn is None
    conn = conn or http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        conn.putrequest(method, path, skip_host=True, skip_accept_encoding=True)
        if host is not None:
            conn.putheader("Host", host)
        for k, v in (headers or {}).items():
            conn.putheader(k, v)
        conn.endheaders()
        response = conn.getresponse()
        body = response.read()
        return response.status, {k.lower(): v for k, v in response.getheaders()}, body
    finally:
        if own:
            conn.close()


def _etag_of(body: bytes) -> str:
    return f'"{fnv1a64(body)}"'


# --- "UI shell" -------------------------------------------------------------------------------------------------

def test_scenario_ui_shell(unit):
    """`/` under an allowed host name answers 200, gzip, the UI's CSP (`m1-web-ui` A9), `no-cache` and an ETag, and the
    body is the gzip of ui/index.html. The same bytes under `/index.html` and with a query string, under each
    name the unit answers to; the ETag is the content hash of what was sent."""
    port = unit.port
    source = (UI_DIR / "index.html").read_bytes()
    etags = set()
    for host in (STATION, f"{STATION}:80", HOSTNAME, f"{HOSTNAME}.local", f"{HOSTNAME.upper()}.LOCAL"):
        for path in ("/", "/index.html", "/?v=1"):
            status, headers, body = fetch(port, "GET", path, host=host)
            assert status == 200, (host, path, status, body)
            assert headers["content-encoding"] == "gzip", headers
            assert headers["content-security-policy"] == CSP, headers
            assert headers["cache-control"] == "no-cache", headers
            assert headers["content-type"] == "text/html; charset=utf-8", headers
            assert headers["content-length"] == str(len(body)), headers
            assert headers["etag"] == _etag_of(body), headers
            assert gzip.decompress(body) == source
            etags.add((headers["etag"], body))
    assert len(etags) == 1, "every route to the shell serves the same representation"


def test_scenario_ui_responses_stay_off_the_api_surface(unit):
    """The API keeps its own headers (`no-store`, JSON, no gzip, no CSP claim needed); an unknown path is still
    the API's 404; a method other than GET on an asset is 405 and carries the UI's CSP."""
    port = unit.port
    status, headers, _ = fetch(port, "GET", "/api/v1/info")
    assert status == 200 and headers["cache-control"] == "no-store" and "content-encoding" not in headers
    status, headers, body = fetch(port, "GET", "/nope")
    assert status == 404 and headers["content-type"] == "application/json" and b"not_found" in body
    for method in ("HEAD", "DELETE"):
        status, headers, body = fetch(port, method, "/")
        assert status == 405, (method, status)
        assert headers["content-security-policy"] == CSP, headers
        assert "content-encoding" not in headers, headers
    status, headers, body = fetch(port, "GET", "/..%2fapi/v1/info")
    assert status == 404, (status, body)


# --- "Revalidation" ---------------------------------------------------------------------------------------------

def test_scenario_revalidation(unit):
    """`/` again with the ETag it received answers 304 with no body (and the validator, the cache policy and the
    CSP repeated); `W/`, a list and `*` match too; another value is a full 200. A 304 leaves the connection
    usable: a second request on the same connection is answered."""
    port = unit.port
    status, headers, body = fetch(port, "GET", "/")
    assert status == 200
    etag = headers["etag"]

    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        for value in (etag, f"W/{etag}", f'"nope", {etag}', "*"):
            status, headers, body = fetch(port, "GET", "/", headers={"If-None-Match": value}, conn=conn)
            assert status == 304, (value, status)
            assert body == b"", (value, body)
            assert headers["etag"] == etag and headers["cache-control"] == "no-cache", headers
            assert headers["content-security-policy"] == CSP, headers
            assert "content-encoding" not in headers, headers
        # The connection survived the 304s: this one is an ordinary answer.
        status, headers, body = fetch(port, "GET", "/index.html", conn=conn)
        assert status == 200 and headers["etag"] == etag and gzip.decompress(body), (status, headers)
    finally:
        conn.close()

    for value in ('"0000000000000000"', etag[:-1], etag + "x", "", "none"):
        status, headers, body = fetch(port, "GET", "/", headers={"If-None-Match": value})
        assert status == 200 and body, (value, status)
        assert headers["etag"] == etag


# --- "Rebinding host on the UI" ---------------------------------------------------------------------------------

def test_scenario_rebinding_host_on_the_ui(unit):
    """A Host that is not an allowed name gets 403 `origin_rejected` on every UI path, with or without a matching
    `If-None-Match` (the check comes before the validator, so a 304 never confirms an asset to a rebinding
    page), for a missing Host, two Hosts, a foreign Origin, and the access point's address while no access point
    runs. The error is the API's envelope and carries the UI's CSP; nothing of the asset is sent."""
    port = unit.port
    _, headers, _ = fetch(port, "GET", "/")
    etag = headers["etag"]
    cases = [
        ("rebinding name", "evil.example.com", {}),
        ("rebinding name with the unit's name as a prefix", f"{HOSTNAME}.evil.com", {}),
        ("another LAN address", "10.0.2.99", {}),
        ("access point address, no AP running", AP_ADDRESS, {}),
        ("foreign host with a valid validator", "evil.example.com", {"If-None-Match": etag}),
        ("foreign origin", STATION, {"Origin": "http://evil.example.com"}),
    ]
    for path in ("/", "/index.html"):
        for what, host, extra in cases:
            status, headers, body = fetch(port, "GET", path, host=host, headers=extra)
            assert status == 403, (what, path, status)
            assert b"origin_rejected" in body, (what, body)
            assert headers["content-type"] == "application/json", headers
            assert headers["content-security-policy"] == CSP, headers
            assert "etag" not in headers and "content-encoding" not in headers, headers
    status, _, body = fetch(port, "GET", "/", host=None)
    assert status == 403 and b"origin_rejected" in body

    # Two Host headers are ambiguous: refused, never first-wins.
    with socket.create_connection(("127.0.0.1", port), timeout=10) as s:
        s.sendall(f"GET / HTTP/1.1\r\nHost: {STATION}\r\nHost: evil.example.com\r\n\r\n".encode())
        s.settimeout(10)
        data = b""
        while b"origin_rejected" not in data:
            chunk = s.recv(4096)
            if not chunk:
                break
            data += chunk
    assert data.startswith(b"HTTP/1.1 403"), data[:80]


# --- the write bound on the largest asset (task 5.10) -----------------------------------------------------------

BUNDLE_BYTES = 80 * 1024  # the upper end of a real UI bundle (60 to 80 KB gzip)
NOISE = f"/debug/noise?bytes={BUNDLE_BYTES}"  # test images only: `hooks.rs` `/debug/noise`
FIRST_CHUNK_BOUND_S = 2.0  # api::write_bound::FIRST_CHUNK_BOUND_MS
CHUNK_BOUND_S = 4.0  # api::write_bound::CHUNK_BOUND_MS
RESPONSE_CAP_S = 30.0  # api::write_bound::RESPONSE_CAP_MS


def _noise(length: int) -> bytes:
    """The `/debug/noise` body: byte i is table[i % 1024], the table the low bytes of xorshift32 from 0x2545f491
    (`hooks.rs` `NOISE`)."""
    x, table = 0x2545F491, bytearray()
    for _ in range(1024):
        x ^= (x << 13) & 0xFFFFFFFF
        x ^= x >> 17
        x ^= (x << 5) & 0xFFFFFFFF
        table.append(x & 0xFF)
    return (bytes(table) * (length // 1024 + 1))[:length]


def _slow_read(response: http.client.HTTPResponse, piece: int, every_s: float) -> bytes:
    body = b""
    while chunk := response.read(piece):
        body += chunk
        time.sleep(every_s)
    return body


def test_scenario_largest_ui_asset_on_a_slow_link(unit):
    """Spec `http-server` "Largest UI asset on a slow link" (task 5.10, constraint from 5.9; the slow-reader test of
    the largest asset): the write bound is 2 s for a response's first kilobyte and 4 s for each further one,
    capped at 30 s, not 2 s per response, so a body the size of the largest UI asset reaches a slow reader whole. The body is `/debug/noise` (test images
    only): 80 KB generated as it is written, through the same `write_all` of slices as an asset body (an embedded
    80 KB asset would not fit the image gate beside the real UI). The reader takes 1 KB every 50 ms (20 KB/s,
    faster than the link, so the time measured is the guest's): esp-emu's user network acknowledges about 1 KB per
    round trip of its delayed ACK, a slow link of about 5 KB/s, so the body takes several seconds to write, over
    twice the 2 s that a whole-response bound allowed (that bound cut it after about 10 KB: `write deadline
    missed`), and under the 30 s cap (17 to 25 s measured, 3.3 to 4.7 KB/s depending on the host's load). Checked:
    the whole body byte for byte within the spec's 30 s, and no deadline missed up to 4.5 s after it, so neither
    during the body nor at its final flush (a cut there would come at most 4 s after the last kilobyte). Not a
    second request on the same connection: esp-emu sometimes delays it past the 1 s idle timeout of a kept-alive
    connection after a long body (1 of 10 runs, the guest closed the connection), which says nothing of the write
    bound.

    What this does not show: a reader that stalls in the middle of a large body being cut 4 s after its last full
    kilobyte, or a slow one at the 30 s cap (esp-emu buffers hundreds of KB of unread data on the host side, so a
    stalled reader does not stall the guest's writes in a test's time; L1 `api::write_bound`, L3 with a real
    zero-window peer)."""
    port = unit.port
    log_from = len(unit.log.read_text(errors="replace"))
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=30)
    try:
        conn.putrequest("GET", NOISE, skip_host=True, skip_accept_encoding=True)
        conn.putheader("Host", STATION)
        conn.endheaders()
        started = time.monotonic()
        response = conn.getresponse()
        assert response.status == 200, response.status
        body = _slow_read(response, 1024, 0.05)
        took = time.monotonic() - started
        print(f"{len(body)} B of {NOISE} in {took:.1f} s ({len(body) / took / 1024:.1f} KB/s)")
        assert response.getheader("Content-Length") == str(BUNDLE_BYTES)
        assert body == _noise(BUNDLE_BYTES)
        assert took > 2 * FIRST_CHUNK_BOUND_S, f"the body took {took:.1f} s: too fast to tell the bounds apart"
        assert took < RESPONSE_CAP_S, f"the body took {took:.1f} s: over the 30 s cap"
        time.sleep(CHUNK_BOUND_S + 0.5)  # a cut of the final flush is logged within 4 s of the last kilobyte
    finally:
        conn.close()
    log = unit.log.read_text(errors="replace")[log_from:]
    assert "write deadline missed" not in log, log
