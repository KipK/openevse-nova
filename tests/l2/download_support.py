"""What the tests of the update by download share (change `m6-github-update`, design D9): an image that carries a
version, the site that publishes it, and the request of the charger.

- `published`: a `test` image with `0.0.0+<version>` in its descriptor, sealed again: no build has a tag there.
- `UpdateSite`: GitHub Pages as the charger sees it, on the host: HTTPS under a test authority, one range at a time on a
  connection that stays open. It can cut, refuse or slow down from a given byte on.
- `use_site`: `POST /debug/update-site`, which sends the next downloads there. The name checked and the path stay those
  of a release.

L2 evidence only.
"""
import json
import os
import re
import ssl
import time
from pathlib import Path

from cryptography import x509
from cryptography.hazmat.primitives import hashes

from test_http import http_request
from test_ota import _auth, _seal
from tls_support import GATEWAY, RSA_ROOT, Issuer, Server

HOST = "kipk.github.io"
ROUTE = "/api/v1/installer/firmware/download"
JSON = {"Content-Type": "application/json"}
VERSION_AT, VERSION_LEN = 48, 32  # the `version` field of `esp_app_desc_t`, in the file
REQUEST = re.compile(rb"GET /openevse-nova/firmware/(v[\d.]+)/nova-(esp32|esp32s3)\.bin HTTP/1\.1\r\nHost: ([^\r]+)\r\n"
                     rb"Range: bytes=(\d+)-(\d+)\r\n\r\n")


def published(image: bytes, version: str) -> bytes:
    """`image` as the release `version` would be: its version is `0.0.0+<version>`."""
    body = bytearray(image)
    body[VERSION_AT:VERSION_AT + VERSION_LEN] = f"0.0.0+{version}".encode().ljust(VERSION_LEN, b"\0")
    return _seal(body)


def build_of(image: bytes) -> str:
    """The version suffix of an unchanged image (`--version-suffix`), as `ota_chain.build_suffix` gives it."""
    return image[VERSION_AT:VERSION_AT + VERSION_LEN].rstrip(b"\0").decode().rsplit(".", 1)[-1]


class UpdateSite(Server):
    """`images`: version -> file. `ranges`: the (first byte, connection number) asked for, in order.
    `wrong`: requests that are not those of the charger.

    `cuts`: at each of these bytes, once, the connection is cut in the middle of the range that holds it. `fails_from`:
    from this byte on, 503. `range_s`: how long each range takes."""

    def __init__(self, images: dict[str, bytes], directory: Path):
        issuer = Issuer(directory)
        issuer.issue("site", "inter-rsa", digest=hashes.SHA256(), names=(x509.DNSName(HOST),))
        self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.context.minimum_version = ssl.TLSVersion.TLSv1_3
        self.context.load_cert_chain(*map(str, issuer.chain("site", "inter-rsa")))
        self.images = images
        self.ranges: list[tuple[int, int]] = []
        self.wrong: list[bytes] = []
        self.cuts: list[int] = []
        self.fails_from: int | None = None
        self.range_s = 0.0
        super().__init__(self._serve)

    def _serve(self, sock, seen) -> None:
        connection = len(self.connections)
        tls = self.context.wrap_socket(sock, server_side=True)
        pending = b""
        while True:
            while b"\r\n\r\n" not in pending:
                chunk = tls.recv(4096)
                if not chunk:
                    return
                pending += chunk
            request = REQUEST.fullmatch(pending)
            if not request or request[3].decode() != HOST:
                self.wrong.append(pending)
                return
            pending = b""
            version, first, last = request[1], int(request[4]), int(request[5])
            self.ranges.append((first, connection))
            time.sleep(self.range_s)
            image = self.images.get(version.decode())
            if image is None:
                tls.sendall(b"HTTP/1.1 404 Not Found\r\nContent-Length: 9115\r\n\r\n")
                tls.sendall(b"x" * 9115)
                continue
            if self.fails_from is not None and last >= self.fails_from:
                tls.sendall(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n")
                continue
            data = image[first:last + 1]
            # Like Pages: the headers in a record of their own, longer than what matters in them.
            tls.sendall((f"HTTP/1.1 206 Partial Content\r\nServer: GitHub.com\r\nContent-Length: {len(data)}\r\n"
                         f"content-range: bytes {first}-{first + len(data) - 1}/{len(image)}\r\n"
                         f"X-Padding: {'p' * 600}\r\n\r\n").encode())
            if cut := next((at for at in self.cuts if first <= at <= last), None):
                self.cuts.remove(cut)
                tls.sendall(data[:len(data) // 2])
                os.close(tls.detach())  # without a word of TLS
                return
            tls.sendall(data)


def use_site(emu, site: UpdateSite) -> None:
    body = json.dumps({"address": GATEWAY, "port": site.port, "authority": RSA_ROOT}).encode()
    status, _, doc = http_request(emu.port, "POST", "/debug/update-site", headers=JSON, body=body, timeout=10)
    assert status == 200, (status, doc)


def download(emu, version: str, timeout_s: float = 400) -> tuple[int, dict]:
    """The request of the page, until its end: the status and the answer."""
    status, _, doc = http_request(emu.port, "POST", ROUTE, headers={**JSON, **_auth(emu)},
                                  body=json.dumps({"version": version}).encode(), timeout=timeout_s)
    print(f"download {version}: {status} {doc}")
    return status, doc
