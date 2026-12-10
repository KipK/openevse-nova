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
CSP = "frame-ancestors 'none'"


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
    """`/` under an allowed host name answers 200, gzip, `frame-ancestors 'none'`, `no-cache` and an ETag, and the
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
