"""L2: the captive portal answers of the access point and the refusals on the station (change m1-setup-network, task
4.1; design D3, I1, I2, I3, I6, I19; specs `http-server` "The access point sends foreign hosts to the setup page",
"Connectivity probes are never answered as a working connection", "Embedded UI assets carry security and cache
headers", `network` "The access point answers every name with its own address").

Two units on esp-emu, each reached through its own forward:
- `ap_unit`: a claimed unit with no stored network. Its access point runs, esp-emu's station joins it
  (`--wifi-fw-ap-password`) and the forward goes through the access point, so the request is read by an access-point
  connection task (Host `192.168.4.1` is the unit's, anything else is foreign);
- `station_unit`: the `l2` fixture, joined to esp-emu's `myssid`, the access point off, forward through the station,
  plus an esp-emu `hostfwd=udp` rule to the guest's port 53 (UDP forwards reach the station stack only, F30).

Limits, stated: (1) the DNS answers of the access point are L1 (proptest) and L3: esp-emu cannot send UDP to the access
point (F30). (2) "No responder on the station side" is a negative check with no positive control at L2: the test
image has no UDP echo and esp-emu's forward does not reach the station's mDNS responder, so a missing answer here
does not by itself prove that the datagram reached the station stack; the guarantee is that no DNS code runs on the
station (L1) and the `captive.dns` counter stays 0. (3) "Access point address through the station" with the access
point kept after a join cannot be run: esp-emu sends a new forwarded connection through the firmware's access point
while that path is up (NETWORKING.md), so a forward through the station of a unit whose access point is up does not
exist; the same refusal through a station-only unit is run, the kept-access-point half is L3 (group 7).

L2 evidence only. Switched on by NOVA_L2_HTTP=1, esp32s3 only. Logs in `artifacts/captive/`.
"""
import os
import socket
import struct
import time

import pytest

from join_support import stats, workdir_for
from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import (AP_ADDRESS, DEFAULT_AP_PSK, HOSTNAME, STATION, Emu, _free_port, _info_ok, chip,  # noqa: F401
                       http_request_retry, image, wait_until)

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

PORTAL = f"http://{AP_ADDRESS}/?portal"
HOME = f"http://{AP_ADDRESS}/"
PROBES = ("/generate_204", "/gen_204", "/hotspot-detect.html", "/library/test/success.html", "/connecttest.txt",
          "/ncsi.txt")
FOREIGN = ("evil.example", "connectivitycheck.gstatic.com", "captive.apple.com", "10.0.2.2", "192.168.4.2",
           "nova-000001.evil.example", "example.com:8080")


@pytest.fixture(scope="module")
def workdir():
    return workdir_for("captive")


@pytest.fixture(scope="module")
def ap_unit(image, chip, workdir):
    nvs = nova_nvs_image(workdir, "ap", [])
    flash = copy_with_nvs(image, workdir, "ap", nvs)
    emu = Emu(chip, flash, workdir / "ap.log", ap_password=DEFAULT_AP_PSK, timeout_s=600)
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        yield emu
    finally:
        emu.stop()


@pytest.fixture(scope="module")
def station_unit(image, chip, workdir):
    nvs = nova_nvs_image(workdir, "station", ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""])
    flash = copy_with_nvs(image, workdir, "station", nvs)
    udp = _free_port()
    emu = Emu(chip, flash, workdir / "station.log", timeout_s=400, extra_net=f",hostfwd=udp:127.0.0.1:{udp}-:53")
    emu.udp_port = udp
    try:
        wait_until(lambda: _info_ok(emu.port, STATION), timeout_s=120, what="HTTP on the station address")
        yield emu
    finally:
        emu.stop()


def get(emu: Emu, method: str, path: str, host: str | None, **kwargs):
    return http_request_retry(emu.port, method, path, host=host, **kwargs)


def assert_redirect(answer, location: str, what: str) -> None:
    status, headers, doc = answer
    assert status == 302, (what, status, headers, doc)
    assert headers["Location"] == location, (what, headers)
    assert doc is None
    assert headers["Content-Length"] == "0", (what, headers)
    assert headers["Cache-Control"] == "no-store", (what, headers)
    assert headers.get("Connection", "").lower() == "close", (what, headers)
    for leak in ("ETag", "Content-Encoding", "Content-Security-Policy", "Set-Cookie"):
        assert leak not in headers, (what, leak, headers)


def captive_count(emu: Emu, host: str) -> tuple[int, int]:
    doc = stats(emu.port, host)
    return doc["captive"]["http"], doc["captive"]["dns"]


# --- through the access point ---------------------------------------------------------------------------------------

def test_scenario_phone_probe(ap_unit):
    """Spec "Phone probe": a phone on the access point requests `http://connectivitycheck.gstatic.com/generate_204`:
    302 to `http://192.168.4.1/?portal`, empty body, connection closed. The other probe paths of the requirement get
    the same answer (never a 204 or a success body), under their own hosts."""
    emu = ap_unit
    assert_redirect(get(emu, "GET", "/generate_204", "connectivitycheck.gstatic.com"), PORTAL, "generate_204")
    for path in PROBES:
        for method in ("GET", "HEAD"):
            assert_redirect(get(emu, method, path, "connectivitycheck.gstatic.com"), PORTAL, f"{method} {path}")


def test_scenario_apple_probe(ap_unit):
    """Spec "Apple probe": `/hotspot-detect.html` with Host `captive.apple.com`: 302 to `?portal`, empty body, and the
    probe never gets Apple's `Success` page."""
    answer = get(ap_unit, "GET", "/hotspot-detect.html", "captive.apple.com")
    assert_redirect(answer, PORTAL, "apple probe")
    assert_redirect(get(ap_unit, "GET", "/library/test/success.html", "captive.apple.com"), PORTAL, "apple success path")


def test_scenario_address_typed_in_a_browser(ap_unit):
    """Spec "Address typed in a browser": `http://example.com/news` on the access point: 302 to `http://192.168.4.1/`
    (no `?portal`: that marker is for the OS probe), empty body."""
    for path in ("/news", "/", "/a/b?c=d", "/favicon.ico"):
        assert_redirect(get(ap_unit, "GET", path, "example.com"), HOME, path)


def test_scenario_foreign_host_on_the_ui_through_the_access_point(ap_unit):
    """Spec "Foreign host on the UI through the access point" (I2): `/` and the UI's own paths under a Host that is
    not allowed get the redirect to `http://192.168.4.1/` with an empty body and none of the UI's headers (no gzip,
    no ETag, no CSP): no byte of Nova data, for GET and HEAD, every foreign name tried."""
    emu = ap_unit
    for host in FOREIGN:
        for method in ("GET", "HEAD"):
            for path in ("/", "/index.html", "/success.html"):
                assert_redirect(get(emu, method, path, host), HOME, f"{method} {host} {path}")


def test_scenario_api_path_under_a_foreign_host(ap_unit):
    """Spec "API path under a foreign host" (I3): `GET /api/v1/state` with Host `evil.example` is 403 `origin_rejected`
    and carries no state; the same for `/api/v1/info`, the events route and the debug routes, whatever the Host."""
    emu = ap_unit
    for host in FOREIGN:
        for path in ("/api/v1/state", "/api/v1/info", "/api/v1/installer/system", "/debug/stats", "/api/v1/events"):
            status, headers, doc = get(emu, "GET", path, host)
            assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (host, path, status, doc)
            assert set(doc) == {"error"} and "Location" not in headers, (host, path, doc, headers)


def test_scenario_write_under_a_foreign_host(ap_unit):
    """Spec "Write under a foreign host": a POST to `/` with Host `evil.example` is 403 `origin_rejected`, not a
    redirect; PUT, DELETE and POST to API paths too (only GET and HEAD are redirected)."""
    emu = ap_unit
    for method, path in (("POST", "/"), ("PUT", "/"), ("DELETE", "/"), ("POST", "/api/v1/commands/pause"),
                         ("PUT", "/api/v1/installer/system"), ("POST", "/generate_204")):
        status, headers, doc = get(emu, method, path, "evil.example", headers={"Content-Type": "application/json"},
                                   body=b"{}")
        assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (method, path, status, doc)
        assert "Location" not in headers, (method, path, headers)


def test_scenario_missing_host_through_the_access_point(ap_unit):
    """Spec "Missing Host": a GET with no Host header through the access point is 403 `origin_rejected`, on `/` and on
    a probe path alike (a redirect needs a Host that was read)."""
    for path in ("/", "/generate_204", "/api/v1/info"):
        status, headers, doc = get(ap_unit, "GET", path, None)
        assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (path, status, doc)
        assert "Location" not in headers


def test_scenario_the_unit_itself_is_still_served_over_the_access_point(ap_unit):
    """The allowed names are not redirected: `192.168.4.1` and the hostname serve the UI and the API, the station
    address is refused through the access point (I19, the half that exists here)."""
    emu = ap_unit
    status, headers, _ = get(emu, "GET", "/", AP_ADDRESS)
    assert status == 200 and headers.get("Content-Encoding") == "gzip", (status, headers)
    assert get(emu, "GET", "/generate_204", AP_ADDRESS)[0] != 302
    status, _, doc = get(emu, "GET", "/api/v1/info", STATION)
    assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (status, doc)


def test_scenario_captive_answers_are_counted(ap_unit):
    """`/debug/stats` `captive.http` counts the redirects chosen and moves by exactly the number sent; refusals (403)
    and served requests do not move it; `captive.dns` stays 0 (no DNS reaches the access point through esp-emu)."""
    emu = ap_unit
    before_http, before_dns = captive_count(emu, AP_ADDRESS)
    for _ in range(3):
        assert_redirect(get(emu, "GET", "/generate_204", "connectivitycheck.gstatic.com"), PORTAL, "counted")
    get(emu, "GET", "/api/v1/state", "evil.example")
    get(emu, "GET", "/api/v1/info", AP_ADDRESS)
    after_http, after_dns = captive_count(emu, AP_ADDRESS)
    print(f"captive.http {before_http} -> {after_http}, captive.dns {before_dns} -> {after_dns}")
    assert after_http - before_http == 3
    assert (before_dns, after_dns) == (0, 0)


# --- through the station --------------------------------------------------------------------------------------------

def test_scenario_foreign_host_through_the_station(station_unit):
    """Spec "Foreign host through the station" (I1): a probe or any path with a foreign Host through the station is 403
    `origin_rejected`, never a redirect and never a body of Nova data, GET, HEAD and POST."""
    emu = station_unit
    for host in FOREIGN[:3] + ("192.168.4.1", "192.168.4.1:80"):
        for method in ("GET", "HEAD"):
            for path in ("/generate_204", "/hotspot-detect.html", "/", "/news", "/api/v1/state", "/debug/stats"):
                status, headers, doc = get(emu, method, path, host)
                assert status == 403 and "Location" not in headers, (method, host, path, status, headers)
                if method == "GET":
                    assert doc["error"]["code"] == "origin_rejected" and set(doc) == {"error"}, (host, path, doc)
        status, headers, doc = get(emu, "POST", "/generate_204", host, headers={"Content-Type": "application/json"},
                                   body=b"{}")
        assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (host, status, doc)


def test_scenario_rebinding_host_on_the_ui(station_unit):
    """Spec "Rebinding host on the UI": `/` through the station with a Host that is not an allowed name is 403
    `origin_rejected`, before the asset lookup (no gzip, no ETag), and the same under the unit's own address is 200."""
    emu = station_unit
    status, headers, doc = get(emu, "GET", "/", "evil.example")
    assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (status, doc)
    assert "ETag" not in headers and "Content-Encoding" not in headers
    assert get(emu, "GET", "/", STATION)[0] == 200


def test_scenario_missing_host_through_the_station(station_unit):
    status, headers, doc = get(station_unit, "GET", "/generate_204", None)
    assert (status, doc["error"]["code"]) == (403, "origin_rejected") and "Location" not in headers


def test_scenario_access_point_address_through_a_station_only_unit(station_unit):
    """Spec "Access point address through the station", the part L2 can run (I19): the access point is off here, a
    request under Host `192.168.4.1` (or an Origin of it) through the station is 403, not served and not redirected.
    With the access point kept beside a connected station the same forward does not exist on esp-emu (module doc):
    L3, group 7."""
    emu = station_unit
    for case in (dict(host=AP_ADDRESS), dict(host=f"{AP_ADDRESS}:80"),
                 dict(host=STATION, headers={"Origin": f"http://{AP_ADDRESS}"})):
        status, headers, doc = get(emu, "GET", "/api/v1/info", **case)
        assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (case, status, doc)
    status, headers, doc = get(emu, "GET", "/", AP_ADDRESS)
    assert (status, doc["error"]["code"]) == (403, "origin_rejected") and "Location" not in headers


def _dns_query(name: str) -> bytes:
    labels = b"".join(bytes([len(p)]) + p.encode() for p in name.split("."))
    return struct.pack(">HHHHHH", 0x4C32, 0x0100, 1, 0, 0, 0) + labels + b"\0" + struct.pack(">HH", 1, 1)


def test_smoke_no_dns_answer_through_the_station_forward(station_unit):
    """SMOKE CHECK ONLY, not evidence for the spec "No responder on the station side" (I6, safety review 0.9 S5): a
    DNS A query for a probe host sent through esp-emu's UDP forward to the guest's port 53 gets no answer in 5 s, three
    times; `captive.dns` stays 0 and the unit keeps answering. There is no positive control at L2 (module doc,
    limit 2): a dead forward gives the same silence, so a green run says nothing about I6. I6 is verified by the
    L1 tests (no DNS code on the station) and at L3 (group 7: a real phone's query on the home network)."""
    emu = station_unit
    before = stats(emu.port, STATION)["captive"]
    answers = []
    for name in ("connectivitycheck.gstatic.com", "captive.apple.com", "example.com"):
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sock.settimeout(5)
        try:
            sock.sendto(_dns_query(name), ("127.0.0.1", emu.udp_port))
            try:
                answers.append(sock.recvfrom(512)[0])
            except (socket.timeout, ConnectionError):
                pass
        finally:
            sock.close()
    time.sleep(1)
    after = stats(emu.port, STATION)["captive"]
    assert answers == [], f"a DNS answer came back through the station: {answers[0][:48]!r}"
    assert after["dns"] == before["dns"] == 0, (before, after)
    assert _info_ok(emu.port, STATION)
    print(f"smoke, not I6 evidence: no DNS answer through the station forward, 3 queries, 0 answers; captive {before} -> {after}")
