"""What the tests of the update by download share (change `m6-github-update`, design D9): an image that carries a
version, the site that publishes it, and the request of the charger.

- `published`: a `test` image with `0.0.0+<version>` in its descriptor, sealed again: no build has a tag there.
- `UpdateSite`: GitHub Pages as the charger sees it, on the host: HTTPS under a test authority, one range at a time on a
  connection that stays open. It can cut, refuse, slow down, or give other answers.
- `use_site`: `POST /debug/update-site`, which sends the next downloads there. The name checked and the path stay those
  of a release.
- `download_unit`, `ready_site`: a unit without a controller, as in test_ota.py, with a time server (no certificate is
  checked without the time) and an MQTT broker, whose connection gives its memory up for each download.

L2 evidence only.
"""
import contextlib
import http.client
import json
import os
import re
import socket
import ssl
import threading
import time
import zlib
from pathlib import Path

import pytest

from cryptography import x509
from cryptography.hazmat.primitives import hashes

from mqtt_support import Broker, nvs_args, wait_state
from nvs_support import copy_with_nvs, nova_nvs_image
from ota_chain import state_doc, stats, wait_confirmed
from sntp_server import SntpServer
from test_http import HOSTNAME, STATION, Emu, _info_ok, http_request, wait_until
from test_ota import OTA_0, _auth, _image, _image_len, _seal
from tls_support import GATEWAY, P384_ROOT, RSA_ROOT, Issuer, Server, silent

HOST = "kipk.github.io"
ROUTE = "/api/v1/installer/firmware/download"
JSON = {"Content-Type": "application/json"}
VERSION_AT, VERSION_LEN = 48, 32  # the `version` field of `esp_app_desc_t`, in the file
RANGE = rb" HTTP/1\.1\r\nHost: (?P<host>[^\r]+)\r\nRange: bytes=(?P<first>\d+)-(?P<last>\d+)\r\n\r\n"
REQUEST = re.compile(rb"GET /openevse-nova/firmware/(v[\d.]+(?:-beta\.\d+)?|[0-9a-f]{7})/nova-(esp32|esp32s3)\.bin"
                     + RANGE)
SNTP_PORT = int(os.environ.get("NOVA_L2_SNTP_PORT", "12123"))
HEAP_NOISE = 512  # of `test_tls_client.py`; the smallest block of a download is over three times this
OFF_STORED_S = 5  # `firmware-update`, "Off during a held update with a starved cache"
ENDED = re.compile(r"^\s*(\d+) INFO\s+\S+: ota: upload \d+: the connection to the site ended at (\d+) B \((\w+)\)$",
                   re.M)
STAMP = r"^\s*(\d+) (?:INFO|WARN)\s+\S+: "
OPENS = "hooks: handshake begins"  # of TLS, once TCP is connected
RUNS = [pytest.mark.skipif(os.environ.get(name) != "1", reason=f"{name} not set")
        for name in ("NOVA_L2_HTTP", "NOVA_L2_MQTT", "NOVA_L2_SNTP")]
RUNS.append(pytest.mark.skipif(os.environ.get("NOVA_L2_CHIP", "esp32s3") != "esp32s3",
                               reason="esp32s3 only: the station"))


def published(image: bytes, version: str) -> bytes:
    """`image` as the release `version` would be: its version is `0.0.0+<version>`."""
    body = bytearray(image)
    body[VERSION_AT:VERSION_AT + VERSION_LEN] = f"0.0.0+{version}".encode().ljust(VERSION_LEN, b"\0")
    return _seal(body)


def build_of(image: bytes) -> str:
    """The version suffix of an unchanged image (`--version-suffix`), as `ota_chain.build_suffix` gives it."""
    return image[VERSION_AT:VERSION_AT + VERSION_LEN].rstrip(b"\0").decode().rsplit(".", 1)[-1]


def images_of_the_site() -> dict:
    """Image A (merged, the unit starts on it), what the site publishes, and the build of each version: compiled in, it
    stays that of the image whatever its descriptor says. Each version is the image that the one before it is not."""
    merged = _image("NOVA_L2_OTA_A", "nova-test-esp32s3-a.merged.bin")
    b = _image("NOVA_L2_OTA_B", "nova-test-esp32s3-b.bin").read_bytes()
    a = merged.read_bytes()[OTA_0:]
    a = a[:_image_len(a)]
    versions = {"v1.2.0": b, "v1.2.1": a, "v1.3.0-beta.2": b, "1a2b3c4": a}
    return {"a_merged": merged, "site": {version: published(image, version) for version, image in versions.items()},
            "build": {version: build_of(image) for version, image in versions.items()}}


def times(text: str, what: str) -> list[int]:
    """When the unit wrote each line that starts with `what` (a pattern), in ms since its start."""
    return [int(ms) for ms in re.findall(STAMP + what, text, re.M)]


def after_mqtt(text: str, what: str) -> int:
    """From the end of MQTT's session to this line, in ms of the unit."""
    return times(text, what)[0] - times(text, "mqtt: yielded$")[0]


def headers(first: int, data: bytes, total: int, etag: str = "") -> bytes:
    """Of the answer of Pages to a range. They are longer than what matters in them."""
    tag = f'ETag: "{etag}"\r\n' if etag else ""
    return (f"HTTP/1.1 206 Partial Content\r\nServer: GitHub.com\r\nContent-Length: {len(data)}\r\n"
            f"content-range: bytes {first}-{first + len(data) - 1}/{total}\r\n{tag}"
            f"X-Padding: {'p' * 600}\r\n\r\n").encode()


def etag_of(file: bytes) -> str:
    """One for one content, as Pages gives it."""
    return f"{zlib.crc32(file):08x}"


def pages(tls, first: int, last: int, image: bytes) -> None:
    """The answer of Pages: the headers in a record of their own."""
    data = image[first:last + 1]
    tls.sendall(headers(first, data, len(image), etag_of(image)))
    tls.sendall(data)


class UpdateSite(Server):
    """`images`: version -> file. `ranges`: the (first byte, connection number) asked for, in order.
    `wrong`: requests that are not those of the charger.

    `answer`: what a range gets, `pages` at first; False closes the connection. `cuts`: at each of these bytes, once,
    the connection is cut in the middle of the range that holds it. `fails_from`: from this byte on, 503. `range_s`,
    `hello_s`: how long each range, each handshake takes. `false`: the certificate is for another name. `mute`: the next
    connections get no answer at all. `hellos`: how many ClientHello came.

    `request`: what the charger may ask for, the key of `images` in its first group.

    `authority`: under that of P-384 the unit has the most to compute, three signatures and a proof."""

    request = REQUEST

    def __init__(self, images: dict[str, bytes], directory: Path, authority: int = RSA_ROOT):
        issuer, self.authority = Issuer(directory), authority
        self.true, self.other = (self._context(issuer, *names) for names in (("site", HOST), ("other", "tls.test")))
        self.hellos = 0
        self.images = images
        self.ranges: list[tuple[int, int]] = []
        self.wrong: list[bytes] = []
        self.cuts: list[int] = []
        self.fails_from: int | None = None
        self.range_s = self.hello_s = 0.0
        self.answer = pages
        self.false = self.mute = False
        super().__init__(self._serve)

    def _context(self, issuer: Issuer, name: str, host: str) -> ssl.SSLContext:
        above, digest = {RSA_ROOT: (("inter-rsa",), hashes.SHA256()),
                         P384_ROOT: (("inter2-p384", "inter-p384"), hashes.SHA384())}[self.authority]
        issuer.issue(name, above[0], digest=digest, names=(x509.DNSName(host),))
        context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        context.minimum_version = ssl.TLSVersion.TLSv1_3
        context.load_cert_chain(*map(str, issuer.chain(name, *above)))
        return context

    def _serve(self, sock, seen) -> None:
        connection = len(self.connections)
        if self.mute:
            return silent(sock, seen)
        sock.recv(1, socket.MSG_PEEK)
        self.hellos += 1
        time.sleep(self.hello_s)
        tls = (self.other if self.false else self.true).wrap_socket(sock, server_side=True)
        pending = b""
        while True:
            while b"\r\n\r\n" not in pending:
                chunk = tls.recv(4096)
                if not chunk:
                    return
                pending += chunk
            request = self.request.fullmatch(pending)
            if not request or request['host'].decode() != HOST:
                self.wrong.append(pending)
                return
            pending = b""
            version, first, last = request[1], int(request['first']), int(request['last'])
            self.ranges.append((first, connection))
            time.sleep(self.range_s)
            image = self.images.get(version.decode())
            if image is None:
                tls.sendall(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9115\r\n\r\n")
                tls.sendall(b"x" * 9115)
            elif self.fails_from is not None and last >= self.fails_from:
                tls.sendall(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
            elif cut := next((at for at in self.cuts if first <= at <= last), None):
                self.cuts.remove(cut)
                data = image[first:last + 1]
                tls.sendall(headers(first, data, len(image), etag_of(image)) + data[:len(data) // 2])
                os.close(tls.detach())  # without a word of TLS
                return
            elif self.answer(tls, first, last, image) is False:
                return


def use_site(emu, site: Server, authority: int = RSA_ROOT) -> None:
    body = json.dumps({"address": GATEWAY, "port": site.port, "authority": authority}).encode()
    status, _, doc = http_request(emu.port, "POST", "/debug/update-site", headers=JSON, body=body, timeout=10)
    assert status == 200, (status, doc)


def download(emu, version: str, timeout_s: float = 400) -> tuple[int, dict]:
    """The request of the page, until its end: the status and the answer."""
    status, _, doc = http_request(emu.port, "POST", ROUTE, headers={**JSON, **_auth(emu)},
                                  body=json.dumps({"version": version}).encode(), timeout=timeout_s)
    print(f"download {version}: {status} {doc}")
    return status, doc


def start(emu, version: str) -> tuple[threading.Thread, dict]:
    """The same in a thread; the result has no `status` if the unit went away."""
    result: dict = {}

    def run():
        try:
            result["status"], result["doc"] = download(emu, version)
        except (OSError, http.client.HTTPException) as e:
            result["gone"] = repr(e)

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    return thread, result


def received(emu) -> int:
    return (state_doc(emu)["firmware_update"] or {}).get("received_bytes", 0)


def wait_received(emu, at_least: int) -> None:
    wait_until(lambda: received(emu) >= at_least, timeout_s=120, step_s=0.25, what=f"{at_least} B received")


def update_over(emu) -> None:
    """The hold is released and no progress is shown."""
    wait_until(lambda: "firmware_update" not in state_doc(emu)["closed_gates"], timeout_s=20, what="the hold released")
    assert state_doc(emu)["firmware_update"] is None


def failed(result: dict, status: int, code: str, reason: str | None = None) -> None:
    error = result["doc"]["error"]
    assert (result["status"], error["code"], error.get("reason")) == (status, code, reason), result


def free_heap(emu) -> int:
    """The level with MQTT connected, its session included: the highest of 2 s, as a request that ends holds 2 KB."""
    wait_state({"port": emu.port, "auth": {}}, "connected", 90)
    levels = []
    for _ in range(5):
        levels.append(stats(emu)["heap"]["free"])
        time.sleep(0.4)
    return max(levels)


def given_back(emu, free: int) -> None:
    """MQTT is connected again and the heap is at its level from before the download."""
    after = free_heap(emu)
    print(f"free heap: {free} B before, {after} B after")
    assert after >= free - HEAP_NOISE


@contextlib.contextmanager
def download_unit(merged: Path, workdir: Path, name: str = "unit", secrets: dict | None = None, **emu):
    workdir.mkdir(parents=True, exist_ok=True)
    with Broker() as broker, SntpServer(SNTP_PORT, ["good"]):
        mqtt, mqtt_secrets = nvs_args(broker)
        nvs = nova_nvs_image(workdir, name,
                             ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", GATEWAY, *mqtt],
                             secrets={**mqtt_secrets, **(secrets or {})})
        unit = Emu("esp32s3", copy_with_nvs(merged, workdir, name, nvs), workdir / f"{name}.log", timeout_s=3600,
                   control=True, **emu)
        try:
            wait_until(lambda: _info_ok(unit.port, STATION), timeout_s=120, what="HTTP on the station address")
            unit.broker = broker
            yield unit
        finally:
            unit.stop()


def accepts_an_update(emu, site: Server, authority: int = RSA_ROOT) -> None:
    """After a start: the image is confirmed, the time is known, and the next downloads go to `site`."""
    wait_confirmed(emu)
    wait_until(lambda: state_doc(emu)["clock"]["state"] == "synced", timeout_s=90, what="the time known")
    use_site(emu, site, authority)


@contextlib.contextmanager
def ready_site(emu, images: dict, workdir: Path, authority: int = RSA_ROOT):
    """The site, freshly set, and a unit that knows the time and accepts an update."""
    with UpdateSite(images["site"], workdir / "certs", authority) as site:
        accepts_an_update(emu, site, authority)
        yield site
        assert not site.wrong, site.wrong
