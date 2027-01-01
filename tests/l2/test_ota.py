"""L2: the firmware upload route and the update in the `config` task (change m1-ota, tasks 3.1 and 3.2; spec
`firmware-update`). esp-emu esp32s3 only, the `test` image, no controller (a Nova image needs no vehicle check).

One unit runs image A (`build.sh test esp32s3 --version-suffix a`, merged, blank `otadata`: confirmed, the bundled
bootloader runs `ota_0`) with a claimed `nvs` (the test PIN), `hostfwd` to its port 80 and esp-emu's control port
(`read-region`: the flash the running machine sees). The tests run in order on it:

- 3.1, the route: refusals without a session, as multipart, chunked, without the PIN (five times, then a login still
  passes: nothing counted), of a large body before it is read (answered about 5 s after the start), during the body
  (at once), a stalled client (10 s), and a slow but steady client (a 1.9 MB body over about 120 s, not cut, refused
  only by its final SHA-256) with a second upload during it (409 `update_in_progress`). For each refusal of a large
  upload, what `curl` reports is printed (architecture re-pass A6). The flash oracle is `/api/v1/info`
  `flash_erases` (no `otadata` erase, and only the sectors received before a refusal) and `otadata` read back.
- 3.2, the update: image B (`--version-suffix b`) uploaded with the PIN: 202 `{project, version, foreign: false}`,
  the restart, `build` ending in `.b`, the mark about 31 s after the new boot, the flash compared byte by byte
  with the flash before the upload (the image range holds B, one `otadata` sector holds the new entry, now
  `Valid`, everything else unchanged, `nvs` included: records unchanged); then image A again from a client that
  closes its connection right after the last byte: the switch, the restart requested within 3000 ms of it, and A
  boots.

L2 evidence only (the emulated chip, its flash and its network); real flash timing and the upstream bootloaders
are L3. Switched on by NOVA_L2_HTTP=1. Images: NOVA_L2_OTA_A (merged) and NOVA_L2_OTA_B (app image), by default
`firmware/esp32/dist/nova-test-esp32s3-{a.merged,b}.bin`. Logs in `artifacts/ota/`.
"""
import base64
import hashlib
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import threading
import time
from pathlib import Path

import pytest

import nvs_support as nv
from nvs_support import SECTOR, TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import HOSTNAME, STATION, Emu, http_request, wait_until

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

DIST = nv.REPO / "firmware" / "esp32" / "dist"
ROUTE = "/api/v1/installer/firmware"
OCTETS = "application/octet-stream"
OTADATA, OTA_0, OTA_1, SLOT_SIZE = 0xE000, 0x10000, 0x1F0000, 0x1E0000  # partitions/min_spiffs.csv
FLASH_SIZE = 4 * 1024 * 1024
BANNER = "nova_esp32::__main: nova-esp32 "
PUBLISHED = "OTA slots, running ota_"
SWITCHED = re.compile(r"^\s*(\d+) INFO\s+nova_esp32::ota: ota: upload \d+: switched", re.M)
RESTART_ASKED = re.compile(r"^\s*(\d+) INFO\s+[\w:]+: (?:restart: answer written or abandoned, restart requested|"
                           r"ota: 3000 ms after the switch, restart requested)", re.M)
MARKED = re.compile(r"^\s*(\d+) INFO\s+nova_esp32::validity: image: running slot marked valid", re.M)


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


def _image(env: str, default: str) -> Path:
    path = Path(os.environ.get(env, DIST / default))
    if not path.is_file():
        _missing(f"{path} not found (set {env}; build.sh test esp32s3 --version-suffix a|b)")
    return path


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "ota"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


@pytest.fixture(scope="module")
def images(workdir):
    """Image A (merged, runs first), B and A's app image (uploads), and the crafted bodies."""
    if os.environ.get("NOVA_L2_CHIP", "esp32s3") != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    for tool in ("esp-emu", "cargo", "curl"):
        if shutil.which(tool) is None:
            _missing(f"{tool} not on PATH")
    a_merged = _image("NOVA_L2_OTA_A", "nova-test-esp32s3-a.merged.bin")
    b = _image("NOVA_L2_OTA_B", "nova-test-esp32s3-b.bin")
    a_app = workdir / "a.bin"
    a_app.write_bytes(a_merged.read_bytes()[OTA_0:OTA_0 + _image_len(a_merged.read_bytes()[OTA_0:])])
    return {"a_merged": a_merged, "b": b, "a": a_app}


def _image_len(data: bytes) -> int:
    """Bytes of an app image (header, segments, padding with the checksum, SHA-256)."""
    pos, _, length = _segments(data)[-1]
    return ((pos + 8 + length) // 16 + 1) * 16 + 32


def _segments(data: bytes) -> list[tuple[int, int, int]]:
    """(header offset, load address, length) of each segment."""
    out, pos = [], 24
    for _ in range(data[1]):
        addr, length = struct.unpack_from("<II", data, pos)
        out.append((pos, addr, length))
        pos += 8 + length
    return out


def _seal(body: bytearray) -> bytes:
    """Recompute the checksum byte and the SHA-256 of an image whose segments were changed."""
    pos, xor = 24, 0xEF
    for _ in range(body[1]):
        _, length = struct.unpack_from("<II", body, pos)
        for byte in body[pos + 8:pos + 8 + length]:
            xor ^= byte
        pos += 8 + length
    end = (pos // 16 + 1) * 16
    out = bytes(body[:pos]) + b"\x00" * (end - 1 - pos) + bytes([xor])
    return out + hashlib.sha256(out).digest()


def _cut_at(image: bytes, at: int) -> bytes:
    """`image` with the segment that holds `at` shortened to end there and made the last one (the segment count
    lowered): the parser then refuses at the checksum byte right after `at` (the rest of the body follows), a
    refusal in the middle of the body. The segment is looked up, not assumed last: the segment order depends on the
    image layout (the esp32s3 nightly of 2026-12-15 had its last segment start past 300,000 B)."""
    segs = _segments(image)
    index = next(i for i, (pos, _, length) in enumerate(segs) if pos + 8 < at <= pos + 8 + length)
    pos, addr, _ = segs[index]
    body = bytearray(image)
    body[1] = index + 1
    struct.pack_into("<II", body, pos, addr, (at - pos - 8) & ~3)
    return bytes(body)


def _grown(image: bytes, total: int) -> bytes:
    """A valid-looking image of about `total` bytes: one more segment of zeros (the XOR checksum is unchanged by
    zeros), resealed, then its last digest byte flipped, so the parser refuses it (`sha256`) only at the end."""
    segs = _segments(image)
    pos = segs[-1][0] + 8 + segs[-1][2]
    extra = (total - len(image) - 8) & ~3
    body = bytearray(image[:pos]) + struct.pack("<II", 0x50000000, extra) + bytes(extra)
    body[1] += 1
    sealed = bytearray(_seal(body))
    sealed[-1] ^= 0xFF
    return bytes(sealed)


@pytest.fixture(scope="module")
def unit(images, workdir):
    nvs = nova_nvs_image(workdir, "unit", ["--fixture", "l2", "--hostname", HOSTNAME, "--sntp-server", ""])
    flash = copy_with_nvs(images["a_merged"], workdir, "unit", nvs)
    emu = Emu("esp32s3", flash, workdir / "unit.log", timeout_s=1500, control=True)
    try:
        wait_until(lambda: http_request(emu.port, "GET", "/api/v1/info", timeout=5)[0] == 200, timeout_s=120,
                   what="HTTP on the station address")
        wait_until(lambda: PUBLISHED in _log(emu), timeout_s=30, what="the published OTA state")
        yield emu
    finally:
        emu.stop()


def _log(emu: Emu) -> str:
    return emu.log.read_text(errors="replace")


def _login(emu: Emu) -> str:
    status, _, doc = http_request(emu.port, "POST", "/api/v1/auth/login", headers={"Content-Type": "application/json"},
                                  body=json.dumps({"pin": TEST_PIN}).encode(), timeout=60)
    assert status == 200, (status, doc)
    return doc["token"]


def _auth(emu: Emu) -> dict[str, str]:
    return {"Authorization": f"Bearer {_login(emu)}", "Nova-Installer-Pin": _pin_header()}


def _pin_header() -> str:
    return base64.b64encode(TEST_PIN.encode()).decode()


def _info(emu: Emu) -> dict:
    status, _, doc = http_request(emu.port, "GET", "/api/v1/info", timeout=10)
    assert status == 200, (status, doc)
    return doc


def _erases(emu: Emu) -> dict:
    return _info(emu)["flash_erases"]


def _otadata(emu: Emu, workdir: Path) -> bytes:
    return emu.read_region(OTADATA, 2 * SECTOR, workdir / "otadata.bin")


BUSY_RETRY_S = 2


def curl_upload(emu: Emu, body: Path, workdir: Path, *, token: str | None, pin: bool = True,
                content_type: str = "application/octet-stream", extra: tuple[str, ...] = (),
                timeout_s: int = 400, query: str = "", host: str = STATION, retry_busy: bool = False) -> dict:
    """POST `body` with curl, as an installer would. Returns curl's exit code, the status, when the first response
    byte came and when it ended (s), whether curl kept the connection, its error line, and the parsed body.

    `retry_busy`, only where the upload is a means of the test: a 503 `busy` is tried once more, `BUSY_RETRY_S` later,
    as a user would. Never where the admission, the refusal, the heap or the yield of MQTT is the subject."""
    out = workdir / "curl-body.json"
    out.unlink(missing_ok=True)
    cmd = ["curl", "-sS", "-v", "-o", str(out), "-w", "%{http_code} %{time_starttransfer} %{time_total}",
           "-H", f"Host: {host}", "-H", "Expect:", "--max-time", str(timeout_s)]
    if token:
        cmd += ["-H", f"Authorization: Bearer {token}"]
    if pin:
        cmd += ["-H", f"Nova-Installer-Pin: {_pin_header()}"]
    if content_type:
        cmd += ["-H", f"Content-Type: {content_type}"]
    cmd += [*extra]
    if "-F" not in extra:
        cmd += ["--data-binary", f"@{body}"]
    cmd.append(f"http://127.0.0.1:{emu.port}{ROUTE}{query}")
    started = time.monotonic()
    run = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout_s + 30)
    code, first, total = (run.stdout.split() + ["0", "0", "0"])[:3]
    try:
        doc = json.loads(out.read_text()) if out.is_file() and out.stat().st_size else None
    except json.JSONDecodeError:
        doc = None
    errors = [line for line in run.stderr.splitlines() if line.startswith("curl:")]
    result = {"rc": run.returncode, "status": int(code), "first_s": float(first), "total_s": float(total),
              "wall_s": time.monotonic() - started, "kept": "left intact" in run.stderr, "error": errors,
              "code": (doc or {}).get("error", {}).get("code"), "doc": doc}
    print(f"curl: {body.name}: rc={result['rc']} status={result['status']} first={result['first_s']:.2f} s "
          f"total={result['total_s']:.2f} s kept={result['kept']} code={result['code']} {errors}")
    if retry_busy and (result["status"], result["code"]) == (503, "busy"):
        print(f"curl: {body.name}: 503 `busy`, one more try in {BUSY_RETRY_S} s")
        time.sleep(BUSY_RETRY_S)
        return curl_upload(emu, body, workdir, token=token, pin=pin, content_type=content_type, extra=extra,
                           timeout_s=timeout_s, query=query, host=host)
    return result


def _refused_without_flash(emu: Emu, workdir: Path, before: dict, otadata: bytes) -> None:
    assert _erases(emu) == before, "a refusal before the body erased flash"
    assert _otadata(emu, workdir) == otadata


def _closed_after_answer(emu: Emu, headers: dict[str, str], body: bytes, expect: bytes) -> None:
    """The same refusal on a raw connection: the answer, then the server closes (curl cannot tell: it reports a
    connection it has not reused yet as "left intact")."""
    head = f"POST {ROUTE} HTTP/1.1\r\nHost: {STATION}\r\n" + "".join(f"{k}: {v}\r\n" for k, v in headers.items())
    s = socket.create_connection(("127.0.0.1", emu.port), timeout=30)
    s.sendall(head.encode() + b"\r\n" + body)
    answer, _, closed = _read_answer(s, 15)
    s.close()
    assert answer.startswith(b"HTTP/1.1 ") and expect in answer, answer[:200]
    assert closed, "the connection was not closed after the answer"


# --- 3.1: the route ---------------------------------------------------------------------------------------------

def test_scenario_upload_without_a_session(unit, images, workdir):
    """401 `unauthorized` (here after the 5 s drain of the unread 1 MB body), the connection closed, no flash."""
    before, otadata = _erases(unit), _otadata(unit, workdir)
    r = curl_upload(unit, images["b"], workdir, token=None)
    assert (r["status"], r["code"]) == (401, "unauthorized") or r["rc"] in (52, 55, 56), r
    _closed_after_answer(unit, {"Content-Type": OCTETS, "Content-Length": "16"}, bytes(16), b'"unauthorized"')
    _refused_without_flash(unit, workdir, before, otadata)


def test_scenario_multipart_upload(unit, images, workdir):
    before, otadata = _erases(unit), _otadata(unit, workdir)
    r = curl_upload(unit, images["b"], workdir, token=_login(unit), content_type="",
                    extra=("-F", f"image=@{images['b']}"))
    assert (r["status"], r["code"]) == (415, "unsupported_media_type") or r["rc"] in (52, 55, 56), r
    form = b"--x\r\nContent-Disposition: form-data; name=image\r\n\r\n" + bytes(16) + b"\r\n--x--\r\n"
    _closed_after_answer(unit, {**_auth(unit), "Content-Type": "multipart/form-data; boundary=x",
                                "Content-Length": str(len(form))}, form, b'"unsupported_media_type"')
    _refused_without_flash(unit, workdir, before, otadata)


def test_scenario_chunked_upload(unit, images, workdir):
    before, otadata = _erases(unit), _otadata(unit, workdir)
    r = curl_upload(unit, images["b"], workdir, token=_login(unit), extra=("-H", "Transfer-Encoding: chunked"))
    assert (r["status"], r["code"]) == (400, "invalid_body") or r["rc"] in (52, 55, 56), r
    _closed_after_answer(unit, {**_auth(unit), "Content-Type": OCTETS, "Transfer-Encoding": "chunked"},
                         b"10\r\n" + bytes(16) + b"\r\n0\r\n\r\n", b'"invalid_body"')
    _refused_without_flash(unit, workdir, before, otadata)


def test_scenario_valid_session_without_the_pin(unit, workdir):
    """401 `pin_required`, not counted: five in a row (the lockout starts at the fifth counted failure), then a
    login with the right PIN still passes."""
    small = workdir / "small.bin"
    small.write_bytes(b"\xE9" + bytes(15))
    token = _login(unit)
    before = _erases(unit)
    for _ in range(5):
        r = curl_upload(unit, small, workdir, token=token, pin=False)
        assert (r["status"], r["code"]) == (401, "pin_required"), r
    assert _login(unit)
    _closed_after_answer(unit, {"Authorization": f"Bearer {token}", "Content-Type": OCTETS, "Content-Length": "16"},
                         bytes(16), b'"pin_required"')
    assert _erases(unit) == before


def test_scenario_empty_body(unit, workdir):
    """`Content-Length: 0` (code review 4.2 B1): 422 `invalid_image`, reason `length` (the parser's verdict on no
    bytes; it was 503 `storage_error`), no flash operation, and the latch released (a second one gets the same)."""
    empty = workdir / "empty.bin"
    empty.write_bytes(b"")
    before, otadata = _erases(unit), _otadata(unit, workdir)
    for _ in range(2):
        r = curl_upload(unit, empty, workdir, token=_login(unit))
        assert (r["status"], r["code"]) == (422, "invalid_image") and r["doc"]["error"]["reason"] == "length", r
    _refused_without_flash(unit, workdir, before, otadata)


def test_scenario_refusal_of_a_large_body(unit, images, workdir):
    """No PIN header, a 1,848,192 B body: the 401 is written about 5 s after the request start (picoserve drains
    the unread body until its request deadline), the connection is closed, no flash operation."""
    large = workdir / "large.bin"
    data = images["b"].read_bytes()
    large.write_bytes((data * 2)[:1_848_192])
    before, otadata = _erases(unit), _otadata(unit, workdir)
    # At 200 KiB/s the body would take 9 s: the 5 s request deadline ends the drain first (esp-emu's network
    # otherwise takes the whole body in about 2 s, and the drain ends with it).
    r = curl_upload(unit, large, workdir, token=_login(unit), pin=False, extra=("--limit-rate", "200k"))
    if r["status"]:
        assert (r["status"], r["code"]) == (401, "pin_required"), r
        assert 4.5 <= r["first_s"] <= 7.5, f"answered {r['first_s']:.2f} s after the start"
    else:
        assert r["rc"] in (52, 55, 56), r
    _refused_without_flash(unit, workdir, before, otadata)


def test_scenario_refusal_during_the_body(unit, images, workdir):
    """An image refused 422 after 300,000 B (its last segment cut there, so the rest is trailing data): the answer
    comes at once, sent at 32 KiB/s (about 9.2 s in, past the 5 s request deadline), long before the rest of the
    1 MB body (30 s); the 73 sectors received
    before it were written, nothing after, `otadata` unchanged."""
    cut = workdir / "cut.bin"
    cut.write_bytes(_cut_at(images["b"].read_bytes(), 300_000))
    before, otadata = _erases(unit), _otadata(unit, workdir)
    r = curl_upload(unit, cut, workdir, token=_login(unit), extra=("--limit-rate", "32k"))
    if r["status"]:
        assert (r["status"], r["code"]) == (422, "invalid_image"), r
        # The parser takes the cut image's end (its digest, about 300,048 B) as the image end, so the next byte
        # is trailing data: `length` (a checksum it checks with the digest would be `checksum`).
        assert r["doc"]["error"].get("reason") in ("length", "checksum"), r["doc"]
        assert r["first_s"] < 300_000 / 32_768 + 3.0, f"answered {r['first_s']:.2f} s after the start"
    else:
        assert r["rc"] in (52, 55, 56), r
        assert r["total_s"] < 300_000 / 32_768 + 3.0
    erased = _erases(unit)
    time.sleep(2)
    assert _erases(unit) == erased, "flash operations went on after the refusal"
    assert erased["app"] - before["app"] == 300_016 // SECTOR, (before, erased)
    assert erased["otadata"] == before["otadata"]
    assert _otadata(unit, workdir) == otadata
    assert "ota: upload refused (422 invalid_image)" in _log(unit)


def _raw_upload(emu: Emu, token: str, length: int) -> socket.socket:
    s = socket.create_connection(("127.0.0.1", emu.port), timeout=60)
    head = (f"POST {ROUTE} HTTP/1.1\r\nHost: {STATION}\r\nAuthorization: Bearer {token}\r\n"
            f"Nova-Installer-Pin: {_pin_header()}\r\nContent-Type: application/octet-stream\r\n"
            f"Content-Length: {length}\r\n\r\n")
    s.sendall(head.encode())
    return s


def _read_answer(s: socket.socket, timeout_s: float) -> tuple[bytes, float, bool]:
    """Everything until the peer closes (a FIN or a reset), when the first byte came, and whether it closed."""
    s.settimeout(timeout_s)
    started, first, data = time.monotonic(), None, b""
    try:
        while chunk := s.recv(4096):
            first = first or time.monotonic() - started
            data += chunk
        return data, first or 0.0, True
    except ConnectionResetError:
        return data, first or 0.0, True
    except socket.timeout:
        return data, first or 0.0, False


def test_scenario_stalled_client(unit, images, workdir):
    """100,000 B, then nothing: 400 `invalid_body` 10 s after the stall, the connection closed, `otadata`
    unchanged; a new upload is then admitted (a corrupted first byte gets its 422 `magic`, not 409)."""
    data = images["b"].read_bytes()
    before, otadata = _erases(unit), _otadata(unit, workdir)
    s = _raw_upload(unit, _login(unit), len(data))
    s.sendall(data[:100_000])
    answer, first, closed = _read_answer(s, 30)
    s.close()
    print(f"stalled client: answer after {first:.2f} s of stall, closed={closed}: {answer[:80]!r}")
    assert answer.startswith(b"HTTP/1.1 400") and b'"invalid_body"' in answer, answer[:200]
    # The stall is 10 s from the first read of the body, and a Nova upload now waits up to 3 s for the hold's proof before
    # it reads (`PROOF_WAIT_MS`, change m2-ota-not-while-charging; this unit has no controller, so the wait runs out).
    assert 9.0 <= first <= 14.0 + 3.0 and closed
    assert _erases(unit)["app"] - before["app"] == 100_000 // SECTOR
    assert _otadata(unit, workdir) == otadata
    bad = workdir / "bad-magic.bin"
    bad.write_bytes(b"\x00" + data[1:])
    r = curl_upload(unit, bad, workdir, token=_login(unit))
    assert (r["status"], r["code"]) == (422, "invalid_image") and r["doc"]["error"].get("reason") == "magic", r


def test_scenario_slow_but_steady_client_and_a_second_upload(unit, images, workdir):
    """A 1.9 MB body at 16 KiB/s (about 116 s) is not cut by a timeout: it is refused only by its last byte (its
    digest flipped, 422 `sha256`). During it a second upload gets 409 `update_in_progress`, the state document shows
    the progress growing, and the first upload goes on. Nothing is switched."""
    grown = workdir / "grown.bin"
    grown.write_bytes(_grown(images["b"].read_bytes(), 1_900_000))
    size = grown.stat().st_size
    assert size <= SLOT_SIZE
    otadata = _otadata(unit, workdir)
    token = _login(unit)
    result: dict = {}
    t = threading.Thread(target=lambda: result.update(curl_upload(unit, grown, workdir, token=token,
                                                                  extra=("--limit-rate", "16k"))))
    t.start()
    time.sleep(20)
    progress = []
    for _ in range(3):
        status, _, doc = http_request(unit.port, "GET", "/api/v1/state", timeout=10)
        assert status == 200
        progress.append(doc.get("firmware_update"))
        time.sleep(3)
    print(f"progress: {progress}")
    assert all(p and p["total_bytes"] == size for p in progress), progress
    assert progress[0]["received_bytes"] < progress[-1]["received_bytes"]
    small = workdir / "second.bin"
    small.write_bytes(images["b"].read_bytes()[:4096])
    second = curl_upload(unit, small, workdir, token=_login(unit), pin=True)
    assert (second["status"], second["code"]) == (409, "update_in_progress"), second
    t.join(timeout=400)
    r = result
    assert r and r["status"] == 422 and r["doc"]["error"].get("reason") == "sha256", r
    assert r["total_s"] >= 100, f"the body took {r['total_s']:.1f} s"
    status, _, doc = http_request(unit.port, "GET", "/api/v1/state", timeout=10)
    assert doc.get("firmware_update") is None
    assert _otadata(unit, workdir) == otadata
    assert not SWITCHED.search(_log(unit))


# --- 3.2: the update --------------------------------------------------------------------------------------------

def _changed(before: bytes, after: bytes) -> list[tuple[int, int]]:
    """Runs [start, end) of differing bytes."""
    runs, i, n = [], 0, len(before)
    while i < n:
        if before[i] != after[i]:
            j = i
            while j < n and before[j] != after[j]:
                j += 1
            runs.append((i, j))
            i = j
        else:
            i += 1
    return runs


def _after_last_banner(emu: Emu) -> str:
    text = _log(emu)
    return text[text.rfind(BANNER):]


def test_scenario_nova_to_nova_update(unit, images, workdir):
    """Image B over A: 202, the restart, B's build in `/api/v1/info`, the mark about 31 s after B's boot, and the
    flash against the flash before the upload: the image range holds B, one `otadata` sector the new entry (sequence
    2, `ota_1`, now `Valid`), every other byte unchanged (the running slot, the rest of the target slot, the other
    `otadata` sector and `nvs`: the records unchanged)."""
    b = images["b"].read_bytes()
    nvs_off, nvs_size = nv.nvs_row()
    before = unit.read_region(0, FLASH_SIZE, workdir / "before.bin")
    erases = _erases(unit)
    banners = _log(unit).count(BANNER)
    r = curl_upload(unit, images["b"], workdir, token=_login(unit))
    assert r["status"] == 202, r
    assert r["doc"]["project"] == "nova-esp32" and r["doc"]["version"].endswith(".b"), r["doc"]
    assert r["doc"]["foreign"] is False
    console = _log(unit)
    switched = SWITCHED.search(console)
    assert switched, "no switch line"
    wait_until(lambda: _log(unit).count(BANNER) > banners, timeout_s=120, what="the restart")
    wait_until(lambda: _info(unit)["build"].endswith(".b"), timeout_s=120, what="image B on the API")
    marked = wait_until(lambda: MARKED.search(_after_last_banner(unit)), timeout_s=90, what="the mark of B")
    print(f"mark of B at {marked.group(1)} ms after its boot")
    assert 30_000 <= int(marked.group(1)) <= 36_000
    after = unit.read_region(0, FLASH_SIZE, workdir / "after.bin")
    image_end = OTA_1 + (len(b) + SECTOR - 1) // SECTOR * SECTOR
    assert after[OTA_1:OTA_1 + len(b)] == b, "the image range does not hold B"
    assert after[OTA_1 + len(b):image_end] == b"\xFF" * (image_end - OTA_1 - len(b))
    # The bundled bootloader gave the blank `otadata` a sequence-1 entry for `ota_0` at the first boot, so the
    # switch wrote sequence 2 (`ota_1`) into the other sector; B's self-mark made it `Valid`.
    entries = [struct.unpack_from("<I20sII", after, OTADATA + i * SECTOR) for i in (0, 1)]
    switched_sector = next(i for i, (seq, _, _, _) in enumerate(entries) if seq == 2)
    assert entries[switched_sector][2] == 2, entries
    at = OTADATA + switched_sector * SECTOR
    allowed = [(OTA_1, image_end), (at, at + SECTOR)]
    outside = [run for run in _changed(before, after) if not any(a <= run[0] and run[1] <= b_ for a, b_ in allowed)]
    print(f"changed outside the image range and the otadata sector: {[(hex(a), b_ - a) for a, b_ in outside]}")
    assert not outside, "flash changed outside the image range and the switched otadata sector"
    assert after[nvs_off:nvs_off + nvs_size] == before[nvs_off:nvs_off + nvs_size]
    print(f"erases during the update (A's counters): {erases}")


def test_scenario_client_gone_after_the_last_byte(unit, images, workdir):
    """Image A from a client that closes right after its last byte: the unit switches, the restart is requested
    within 3000 ms of the switch, and A boots."""
    a = images["a"].read_bytes()
    assert MARKED.search(_after_last_banner(unit)), "B is not confirmed yet"
    banners = _log(unit).count(BANNER)
    from_ = len(_log(unit))
    s = _raw_upload(unit, _login(unit), len(a))
    s.sendall(a)
    s.close()
    wait_until(lambda: _log(unit).count(BANNER) > banners, timeout_s=300, what="the restart")
    console = _log(unit)[from_:]
    switched = SWITCHED.search(console)
    assert switched, "no switch line"
    asked = RESTART_ASKED.search(console, switched.end())
    assert asked, "no restart request after the switch"
    gap = int(asked.group(1)) - int(switched.group(1))
    print(f"restart requested {gap} ms after the switch")
    assert 0 <= gap <= 3000
    wait_until(lambda: _info(unit)["build"].endswith(".a"), timeout_s=120, what="image A on the API")
