"""L2: the certificate of the MQTT broker and the option `tls` with a broker in clear (change `m6-mqtt-tls`,
tasks 1.4 and 3.1; specs `config`, `local-api`, `api-auth`, `mqtt`; design D2, D3, D6), on `test_reset.chain_unit`
(esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator) and a Mosquitto broker in
clear. One unit for the file, in file order, a vehicle charging; its whole data partition holds random bytes before the
first start, as a file system of the upstream firmware would leave.

The oracles are the API, the flash read back (esp-emu `read-region`), the console and the broker's own log. The
`history-hold` hook holds each step of a store, so that a request can come while it runs.

The broker has no TLS here: with `tls` on, no session opens. The encrypted one is in `test_mqtt_tls.py`.

L2 evidence only: esp-emu, a simulated controller and vehicle. Needs NOVA_L2_MQTT=1 and the switches of `test_mqtt.py`
(ci-run.sh sets them for `nova`), esp32s3 only, and for the update NOVA_L2_OTA_B (the `test` image built with
`--version-suffix b`). Logs in `artifacts/mqtt-certificate/`.
"""
import contextlib
import json
import os
import random
import re
import socket
import threading
import time
import types
import zlib
from datetime import datetime, timedelta, timezone
from pathlib import Path

import pytest
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID

from console_support import api, emu_log, login, stats, try_state
from mqtt_support import (BASE, CLIENT_ID, MQTT, Broker, get, nvs_args, put, put_resource, settings, split, states_in_log,
                          wait_state)
from nvs_support import SECTOR, TEST_PIN, nova_nvs_image, nvs_offset
from test_http import STATION, http_request, wait_until
from test_mqtt import _Silent
from test_ota import curl_upload
from test_reset import BANNER, CONFIRMED, FRESH, REBOOT_WAIT_S, RESET, RESTART, _missing, chain_unit
from test_session_history import _in_order, _restart, _sectors, _spiffs, _wait_line, _wait_up
from test_flash_churn import USER_STORED
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

FIXTURES = Path(__file__).parents[2] / "crates/api/tests/certificates"
CERTIFICATE = "/api/v1/installer/mqtt/certificate"
AVAILABILITY = f"{BASE}/availability"
DER = "application/octet-stream"
CERTIFICATE_MAX = 2048
# The data partition, and the certificate's place in it (design D2).
SECTORS, PLACE = 32, 30
MARK = b"NvC\x01"
REQUESTED = "restart: answer written or abandoned, restart requested"
OFF_BOUND_MS = 1000  # spec `config` "Off during a store"
# What an update leaves free (`ota::HEAP_RESERVE_BYTES`): a store is refused under it, its two copies counted.
RESERVE = 57_496
STA_HTTP_TASKS = 7  # the connections that serve the station (`net.rs`)


def _artifacts(name: str) -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt-certificate" / name


# ---- helpers -------------------------------------------------------------------------------------------------------

def _authority(length: int) -> bytes:
    """A self-signed P-256 certificate of exactly `length` bytes, filled up by an extension."""
    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "nova l2 long")])
    start = datetime.now(timezone.utc) - timedelta(days=1)

    def made(filler: int) -> bytes:
        return (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
                .serial_number(1 << 64).not_valid_before(start).not_valid_after(start + timedelta(days=365))
                .add_extension(x509.BasicConstraints(ca=True, path_length=None), critical=True)
                .add_extension(x509.UnrecognizedExtension(x509.ObjectIdentifier("1.3.6.1.4.1.55555.1"), b"x" * filler),
                               critical=False)
                .sign(key, hashes.SHA256()).public_bytes(serialization.Encoding.DER))

    # The length of a signature moves by a byte or two from one to the next.
    filler = length - len(made(1000)) + 1000
    return next(der for _ in range(200) if len(der := made(filler)) == length)


def _send(unit, method: str, body: bytes = b"", *, session: bool = True, kind: str | None = None) -> tuple[int, dict]:
    headers = {"Content-Type": kind or (DER if method == "PUT" else "application/json"), **(unit["auth"] if session else {})}
    status, _, doc = http_request(unit["port"], method, CERTIFICATE, headers=headers, body=body, timeout=40)
    return status, doc


def _store(unit, der: bytes) -> None:
    """Stored, once the image is marked valid (409 before, as for the MQTT settings)."""
    status, doc = wait_until(lambda: (a := _send(unit, "PUT", der))[0] != 409 and a, timeout_s=120,
                             what="the image marked valid", step_s=2)
    assert (status, doc) == (200, {"certificate_set": True}), (status, doc)


def _code(answer: tuple[int, dict | None]) -> tuple[int, str]:
    return answer[0], answer[1]["error"]["code"]


def _place(unit) -> bytes:
    return _sectors(unit, SECTORS)[PLACE]


def _on_flash(der: bytes) -> bytes:
    """The sector that holds `der`: mark, length, checksum, certificate (D2, `config::certificate_checksum`)."""
    length = len(der).to_bytes(4, "little")
    checksum = zlib.crc32(length + zlib.crc32(der).to_bytes(4, "little"))
    return (MARK + length + checksum.to_bytes(4, "little") + der).ljust(SECTOR, b"\xff")


def _hold(unit, ms: int) -> None:
    status, doc = api(unit, "POST", "/debug/history-hold", {"ms": ms})
    assert status == 200, (status, doc)


@contextlib.contextmanager
def _held_store(unit, der: bytes, ms: int):
    """A PUT of `der` whose four steps last `ms` each, entered once the first one is held. Yields the offset of the
    console before it and the list its answer goes to; leaves once it is answered."""
    _hold(unit, ms)
    start, answers = len(emu_log(unit)), []

    def run() -> None:
        try:
            answers.append(_send(unit, "PUT", der))
        except OSError as e:  # a restart cut it
            answers.append(e)

    sender = threading.Thread(target=run)
    sender.start()
    try:
        _wait_line(unit, "hooks: certificate erase held", start, timeout_s=15)
        yield start, answers
    finally:
        sender.join(60)
    assert answers, "the PUT got no answer"


def _mode(unit, mode: str) -> None:
    status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": mode})
    assert status == 200, (status, doc)


def _ask_restart(unit) -> tuple[int, int]:
    """An installer restart, which waits up to 8 s for the next observation of the `config` task (`config-delay`).
    (banners, offset of the console) before it, for `_wait_up`."""
    before = emu_log(unit).count(BANNER), len(emu_log(unit))
    assert api(unit, "POST", "/debug/config-delay", {"ms": 8000})[0] == 200
    status, doc = api(unit, "POST", RESTART, {}, session=True)
    assert (status, doc) == (202, {}), (status, doc)
    # The request follows the answer by a millisecond or so: a store asked in between is still taken.
    _wait_line(unit, REQUESTED, before[1], timeout_s=10)
    return before


def _opened(unit) -> list[str]:
    """The connections of the unit in the broker's log, those without a CONNECT included: its other clients run inside
    the container."""
    return [line for _, line in unit["broker"].log_lines("New connection from")
            if "127.0.0.1" not in line and "::1" not in line]


def _sessions(unit) -> list[str]:
    """Its connections that sent a CONNECT."""
    return [line for _, line in unit["broker"].connections() if CLIENT_ID in line]


def _new_session(unit, mark: int) -> None:
    """The session open at `mark` ends in order, then another one starts."""
    offline = unit["sub"].wait(AVAILABILITY, "offline", mark=mark, timeout_s=10)
    unit["sub"].wait(AVAILABILITY, "online", mark=unit["sub"].messages.index(offline), timeout_s=40)
    wait_state(unit, "connected", 20)


# ---- one unit, in file order ---------------------------------------------------------------------------------------

@pytest.fixture(scope="module")
def unit():
    junk = [random.Random(seed).randbytes(SECTOR) for seed in range(SECTORS)]

    def prepare(flash: Path) -> None:
        with flash.open("r+b") as f:
            f.seek(_spiffs(flash))
            f.write(b"".join(junk))

    with Broker() as home, home.subscribe(f"{BASE}/#") as sub:
        args, secrets = nvs_args(home)
        with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts("main"), emu_timeout="2400s",
                        nvs_args=tuple(args), secrets=secrets or None, prepare=prepare) as chain:
            sub.wait(AVAILABILITY, "online", timeout_s=90)
            yield {**chain, "broker": home, "sub": sub, "junk": junk, "long": _authority(CERTIFICATE_MAX)}


P256 = (FIXTURES / "p256.der").read_bytes()
ED25519 = (FIXTURES / "ed25519.der").read_bytes()


def test_scenario_certificate_stored_over_data_of_another_firmware(unit):
    """`config` "Data of another firmware" and "History beside it", `local-api` "Certificate stored" on a clear session:
    other data is no certificate; the store writes the one sector as the design says and no other; the session ends in
    order and comes back."""
    assert get(unit)["certificate_set"] is False
    mark = unit["sub"].mark()
    _store(unit, P256)
    _new_session(unit, mark)
    assert get(unit)["certificate_set"] is True
    now = _sectors(unit, SECTORS)
    assert now[PLACE] == _on_flash(P256)
    assert [i for i in range(SECTORS) if now[i] != unit["junk"][i]] == [PLACE], "another sector was touched"


def test_scenario_refused_certificates_change_nothing(unit):
    """`local-api` "Unsupported key", "Text instead of DER", "Client gone during the sending", and a body too long.
    Nothing is written and the session to the broker stays."""
    pem = x509.load_der_x509_certificate(P256).public_bytes(serialization.Encoding.PEM)
    opened, start = len(_opened(unit)), len(emu_log(unit))
    for body in (ED25519, pem, P256[:-1], P256 + b"\0", b""):
        status, doc = _send(unit, "PUT", body)
        assert (status, doc["error"]["code"]) == (422, "invalid_field"), (len(body), status, doc)
        assert doc["error"]["field"] == "certificate", doc
    assert _code(_send(unit, "PUT", unit["long"] + b"\0")) == (413, "body_too_large")
    assert _code(_send(unit, "PUT", P256, kind="application/json"))[0] == 415

    head = (f"PUT {CERTIFICATE} HTTP/1.1\r\nHost: {STATION}\r\nContent-Type: {DER}\r\n"
            f"Authorization: {unit['auth']['Authorization']}\r\nContent-Length: {len(unit['long'])}\r\n\r\n").encode()
    free = stats(unit)["heap"]["free"]
    for _ in range(STA_HTTP_TASKS + 2):  # no connection stays taken
        with socket.create_connection(("127.0.0.1", unit["port"]), timeout=5) as s:
            s.sendall(head + unit["long"][:1500])
            time.sleep(0.5)
    wait_until(lambda: stats(unit)["heap"]["free"] > free - 1024, timeout_s=20, what="the memory of the bodies back")

    assert "certificate" not in "".join(l for l in emu_log(unit)[start:].splitlines() if "WARN" in l)
    assert _place(unit) == _on_flash(P256)
    assert len(_opened(unit)) == opened and get(unit)["status"]["state"] == "connected"


def test_scenario_no_session_even_while_the_mqtt_page_is_open(unit):
    """`api-auth` "Broker certificate while the MQTT page is open"."""
    opened = len(_opened(unit))
    for pages in (["mqtt"], []):
        answer = api(unit, "PUT", "/api/v1/installer/access", {"open_pages": pages, "current_pin": TEST_PIN},
                     session=True)
        assert answer[0] == 200, answer
        assert api(unit, "GET", "/api/v1/installer/mqtt")[0] == (200 if pages else 401)
        for method, body in (("PUT", unit["long"]), ("DELETE", b"")):
            assert _code(_send(unit, method, body, session=False)) == (401, "unauthorized"), (pages, method)
    assert _place(unit) == _on_flash(P256) and len(_opened(unit)) == opened


def test_scenario_replaced_with_an_off_and_a_removal_during_the_store(unit):
    """`config` "Off during a store" and `local-api` "Store and removal at once", on the longest certificate. Each step is
    held 400 ms: the Off is on flash before the store goes on to its end, and the removal is refused."""
    mark = unit["sub"].mark()
    with _held_store(unit, unit["long"], 400) as (start, answers):
        before = stats(unit)["uptime_ms"]
        status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})
        assert status == 200, (status, doc)
        assert _code(_send(unit, "DELETE")) == (503, "busy")
        assert not answers, "the store ended before the two requests: nothing tested"
    _hold(unit, 0)
    assert answers == [(200, {"certificate_set": True})], answers
    console = emu_log(unit)[start:]
    stored = USER_STORED.search(console)
    assert stored, "the Off was not stored"
    print(f"Off stored {int(stored.group(1)) - before} ms after it was asked")
    assert int(stored.group(1)) - before <= OFF_BOUND_MS
    assert stored.start() < console.find("hooks: certificate mark held"), console[-3000:]
    assert _place(unit) == _on_flash(unit["long"])
    _new_session(unit, mark)


def test_scenario_kept_after_a_restart_and_after_an_update(unit):
    """`config` "Update"; the clear session connects as before after both, and the update takes the memory of the MQTT
    session. Another certificate is stored while the image is written: its steps go between two flash calls of the
    update, and both end well. `mqtt` "Faulty broker after an update": `tls` is turned on meanwhile too, and the new image
    opens no connection to the broker before it is marked valid, then it does."""
    image = Path(os.environ.get("NOVA_L2_OTA_B",
                                Path(__file__).parents[2] / "firmware/esp32/dist/nova-test-esp32s3-b.bin"))
    if not image.is_file():
        _missing(f"{image} not found (set NOVA_L2_OTA_B; build.sh test esp32s3 --version-suffix b)")
    _restart(unit)
    login(unit)
    assert get(unit)["certificate_set"] is True
    wait_state(unit, "connected", 90)
    banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
    token = unit["auth"]["Authorization"].removeprefix("Bearer ")
    uploads = []
    upload = threading.Thread(target=lambda: uploads.append(
        curl_upload(types.SimpleNamespace(port=unit["port"]), image, unit["workdir"], token=token)))
    upload.start()
    try:
        _wait_line(unit, "sectors at", start, timeout_s=60)
        time.sleep(3)
        assert _send(unit, "PUT", P256) == (200, {"certificate_set": True})
        put_resource(unit, MQTT, split(settings(unit["broker"], tls=True))[0])
        assert not uploads, "the upload ended before the store: nothing tested"
    finally:
        upload.join(400)
    opened = len(_opened(unit))
    assert uploads and uploads[0]["status"] == 202, uploads
    _wait_up(unit, banners, start)
    status, info = api(unit, "GET", "/api/v1/info")
    assert status == 200 and info["build"].endswith(".b"), (status, info)
    login(unit)
    assert get(unit)["certificate_set"] is True and _place(unit) == _on_flash(P256)
    wait_until(lambda: get(unit)["status"]["state"] == "backoff", timeout_s=20, what="the network, and no attempt")
    early = len(_opened(unit)) - opened
    console = emu_log(unit)[start:]
    assert "image: running slot marked valid" not in console, "marked already: nothing tested"
    assert early == 0 and "mqtt: connecting" not in console.rsplit(BANNER, 1)[-1], "a connection during the trial"
    _wait_line(unit, "image: running slot marked valid", start, timeout_s=120)
    wait_until(lambda: len(_opened(unit)) > opened, timeout_s=30, what="a connection once it is marked")
    put(unit, settings(unit["broker"], tls=False))
    wait_state(unit, "connected", 90)


def test_scenario_restart_asked_during_a_store(unit):
    """A restart asked while a certificate is replaced waits for the flash call under way (`OP_IN_FLIGHT`) and, the steps
    following one another, for the whole store: its bound is 10 s. A cut between two steps, and inside one, is L1."""
    with _held_store(unit, unit["long"], 1000) as (start, answers):
        old = _restart(unit)
    assert answers == [(200, {"certificate_set": True})], answers
    _in_order(emu_log(unit)[start:], REQUESTED, "hooks: certificate mark held", "restart: configuration settled", BANNER)
    assert re.search(r"waited for observation \w+, store true,", old), old[-1500:]
    login(unit)
    assert get(unit)["certificate_set"] is True and _place(unit) == _on_flash(unit["long"])


def test_scenario_store_asked_while_a_restart_waits(unit):
    """`local-api` "Store asked while a restart waits": a store and a removal are refused, and the former certificate is
    there after the restart."""
    before = _ask_restart(unit)
    assert _code(_send(unit, "PUT", P256)) == (503, "busy")
    assert _code(_send(unit, "DELETE")) == (503, "busy")
    console = _wait_up(unit, *before)
    assert "restart: configuration settled" in console and "certificate" not in console[:console.find(BANNER)], console
    login(unit)
    assert get(unit)["certificate_set"] is True and _place(unit) == _on_flash(unit["long"])


def test_scenario_no_attempt_once_a_restart_is_requested(unit):
    """`mqtt` "Restart requested": the broker stops, an Off is given and a restart asked, which waits for its store; the
    broker is then back, for several seconds before the reset. No connection is opened in that time: without the
    restart the attempts after a loss come 1, 2 and 4 s apart. Nova restarts in mode Off."""
    wait_state(unit, "connected", 90)
    start = len(emu_log(unit))
    _mode(unit, "normal")
    wait_until(lambda: USER_STORED.search(emu_log(unit)[start:]), timeout_s=30, what="mode Normal stored", step_s=0.5)
    unit["broker"].stop()
    wait_until(lambda: get(unit)["status"]["state"] != "connected", timeout_s=20, what="the session lost", step_s=0.2)
    opened = len(_opened(unit))
    _mode(unit, "off")
    before = _ask_restart(unit)
    unit["broker"].resume()
    wait_until(lambda: emu_log(unit).count(BANNER) > before[0], timeout_s=30, what="the restart", step_s=0.1)
    opened = len(_opened(unit)) - opened
    console = _wait_up(unit, *before)
    console = console[:console.find(BANNER)]
    waited = re.search(r"settled after (\d+) ms", console)
    assert waited and int(waited.group(1)) >= 5000, f"the restart did not wait: nothing tested\n{console[-1500:]}"
    assert "mqtt: connecting" not in console[console.index(REQUESTED):], console
    assert opened == 0, "a connection was opened"
    assert try_state(unit)["mode"] == "off"
    login(unit)
    # The observer went with the broker it was connected to.
    unit["sub"].close()
    unit["sub"] = unit["broker"].subscribe(f"{BASE}/#")
    wait_state(unit, "connected", 120)


def test_scenario_restart_ends_an_attempt_under_way(unit):
    """Design D6 and its failure modes: an attempt that waits for the answer of the broker ends when a restart is
    requested, not with the 10 s of its wait or with the reset."""
    with _Silent() as silent:
        put(unit, settings(unit["broker"], port=silent.port))
        wait_until(lambda: silent.received, timeout_s=60, what="the CONNECT at the silent broker", step_s=0.2)
        assert get(unit)["status"]["state"] == "connecting"
        before = _ask_restart(unit)
        console = _wait_up(unit, *before)
    console = console[:console.find(BANNER)]
    asked = int(re.search(rf"^\s*(\d+) .*{re.escape(REQUESTED)}", console, re.M).group(1))
    ended = [ms for ms, state in states_in_log(console) if state == "backoff" and ms >= asked]
    assert ended and ended[0] - asked <= 500, (asked, ended, console[-1500:])
    login(unit)
    mark = unit["sub"].mark()
    put(unit, settings(unit["broker"]))
    unit["sub"].wait(AVAILABILITY, "online", mark=mark, timeout_s=60)


def test_scenario_encryption_on_with_a_broker_in_clear(unit):
    """`mqtt` "Broker without TLS": a broker in clear is no broker once `tls` is on. The open session ends, the broker sees
    connections without a CONNECT, never a clear session, and the status says why. Turned off, the clear session is back."""
    mark = unit["sub"].mark()
    sessions = len(_sessions(unit))
    put(unit, settings(unit["broker"], tls=True))
    unit["sub"].wait(AVAILABILITY, "offline", mark=mark, timeout_s=10)
    opened = len(_opened(unit))
    _store(unit, unit["long"])  # a change attempts at once
    wait_until(lambda: len(_opened(unit)) > opened, timeout_s=45, what="a connection to the broker", step_s=1)
    until = time.monotonic() + 30
    while time.monotonic() < until:
        doc = get(unit)
        assert doc["status"]["state"] in ("connecting", "backoff"), doc
        time.sleep(1)
    assert doc["tls"] is True and doc["status"]["last_error"] == "tls_handshake", doc
    assert len(_sessions(unit)) == sessions, "a session in clear"
    mark = unit["sub"].mark()
    put(unit, settings(unit["broker"], tls=False))
    unit["sub"].wait(AVAILABILITY, "online", mark=mark, timeout_s=60)
    assert len(_sessions(unit)) == sessions + 1


def test_scenario_certificate_removed(unit):
    """`local-api`, the DELETE: the sector is erased, the session ends and comes back; a second removal is answered
    alike. Before it, "A PUT SHALL also get 503 without the memory": a store that would leave less than the reserve of
    an update is refused and changes nothing, and the removal is not."""
    wait_state(unit, "connected", 30)
    # Well below the reserve: this request holds 4 KB or more while it measures, free again when the PUT comes.
    status, doc = api(unit, "POST", "/debug/heap-leave", {"bytes": RESERVE - 12_288})
    assert status == 200, (status, doc)
    try:
        held = _place(unit)
        assert _send(unit, "PUT", P256) == (503, {"error": {"code": "busy"}})
        assert _place(unit) == held == _on_flash(unit["long"])
        mark = unit["sub"].mark()
        assert _send(unit, "DELETE") == (200, {"certificate_set": False})
    finally:  # else every later store is refused too
        assert api(unit, "POST", "/debug/heap-leave", {"bytes": 0})[0] == 200
    _new_session(unit, mark)
    assert get(unit)["certificate_set"] is False and _place(unit) == b"\xff" * SECTOR
    assert _send(unit, "DELETE") == (200, {"certificate_set": False})


def test_scenario_factory_reset_during_a_store(unit):
    """`config` "Broker certificate erased" and "MQTT password erased by the reset": a reset asked while a certificate is
    replaced drops that store and erases the sector; a new owner finds neither a certificate nor the option."""
    put(unit, settings(unit["broker"], tls=True))
    _store(unit, P256)
    banners = emu_log(unit).count(BANNER)
    # The reset takes about 5 s to prove the pause before it orders the erase.
    with _held_store(unit, unit["long"], 2500) as (start, answers):
        status, doc = api(unit, "POST", RESET, json.loads(CONFIRMED), session=True, timeout=60)
        assert (status, doc) == (202, {}), (status, doc)
    assert answers != [(200, {"certificate_set": True})], answers
    wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=REBOOT_WAIT_S, what="the unit to restart")
    wait_until(lambda: FRESH in emu_log(unit)[start:], timeout_s=60, what="the unit back, unclaimed", step_s=0.5)
    console = emu_log(unit)[start:]
    _in_order(console, "reset: answer written or abandoned, erase ordered", "hooks: certificate erase held",
              "config: Erased(",
              "config: factory reset complete", BANNER)
    assert "hooks: certificate mark held" not in console, console[-3000:]
    assert _place(unit) == b"\xff" * SECTOR

    nvs = nova_nvs_image(unit["workdir"], "again", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", "",
                                                    "--installer-max-ma", "16000", "--phases", "1"])
    banners, start = emu_log(unit).count(BANNER), len(emu_log(unit))
    assert _control(unit["emu_ctl"], f"write-region {nvs_offset():#x} {nvs}") == "ok", "write-region"
    assert _control(unit["emu_ctl"], "reset") == "ok"
    _wait_up(unit, banners, start)
    login(unit)
    doc = get(unit)
    assert (doc["certificate_set"], doc["tls"], doc["enabled"]) == (False, False, False), doc
