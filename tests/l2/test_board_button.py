"""L2: the button of the Wi-Fi board (change `m4-physical-recovery`, design D1 and D2, task 2.2; spec `network`
"Temporary access from the board" and "Temporary access ends by itself"; task 1.3: the stages and prompts).

The esp32s3 test image has no button driver: `POST /debug/button {"hold_ms": n}` holds a simulated button down, and
`POST /debug/ap-window {"s": n}` shortens the 300 s of the access. Both are test hooks; the release image has
neither (`test_hooks.py`). The GPIO0 pin itself, the lights and a real phone are L3.

One esp-emu unit per test, without relay or simulator: a claimed unit whose stored network is esp-emu's `myssid`,
with a custom access-point password that esp-emu's station uses to join the firmware's own access point. What this
shows is the emulated radio only. Switched on by NOVA_L2_NETWORK=1 (ci-run.sh sets it for `nova` images), esp32s3
only. Logs and `figures.json` in `artifacts/board-button/`.
"""
import base64
import contextlib
import http.client
import json
import os
import re
import shutil
import socket
import threading
import time
from pathlib import Path

import pytest

from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import AP_ADDRESS, STATION, Emu, chip, http_request, image, wait_until  # noqa: F401
from test_network import CUSTOM_AP_PSK, DEFAULT_AP_PSK, ESP_EMU_PSK, JOINED, _assert_no_secret, _lines

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_NETWORK") != "1", reason="NOVA_L2_NETWORK not set")

JSON = {"Content-Type": "application/json"}
BANNER = "nova-esp32 "
ASKED = "button: access point asked"
IGNORED = "button: access point ignored"
OPENED = "wifi: access from the board"
AP_UP = "wifi: access point '"
STATION_ONLY = "wifi: station only"
ADDRESS = "net: station address 10.0.2."
# The address is logged when it changes only: a reconnection after a radio change shows as this.
CONNECTED = "wifi: station connected"
FIGURES: dict = {}


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "board-button"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    yield base
    (base / "figures.json").write_text(json.dumps(FIGURES, indent=1) + "\n")


class Unit:
    def __init__(self, emu: Emu):
        self.emu = emu
        self.auth: dict[str, str] = {}
        self.host = STATION

    def log(self) -> str:
        return self.emu.log.read_text(errors="replace")

    def times(self, needle: str) -> list[int]:
        """Device ms of every firmware line that contains `needle`."""
        return [ms for ms, msg in _lines(self.log()) if needle in msg]

    def seen(self, needle: str, count: int = 1, *, timeout_s: float = 60) -> int:
        """Device ms of the `count`th line that contains `needle`, waited for."""
        found = wait_until(lambda: (t := self.times(needle))[count - 1:] and t, timeout_s=timeout_s, step_s=0.2,
                           what=f"line {count} of {needle!r}")
        return found[count - 1]

    def request(self, method: str, path: str, *, body: bytes = b"", auth: bool = True, timeout: float = 10):
        """One request through `hostfwd`, retried while the radio changes. esp-emu forwards it to the station's
        address, or to the access point's once its station has joined that (it stays so until the access point
        stops): a refused `Host` tells which one it is."""
        deadline = time.monotonic() + 40
        while True:
            try:
                answer = http_request(self.emu.port, method, path, host=self.host,
                                      headers={**JSON, **(self.auth if auth else {})}, body=body, timeout=timeout)
                if not (answer[0] == 403 and answer[2]["error"]["code"] == "origin_rejected"):
                    return answer
                self.host = AP_ADDRESS if self.host == STATION else STATION
            except (OSError, http.client.HTTPException):
                if time.monotonic() > deadline:
                    raise
            assert time.monotonic() < deadline, (method, path, "no answer")
            time.sleep(0.5)

    def post(self, path: str, **body) -> None:
        status, _, doc = self.request("POST", path, body=json.dumps(body).encode())
        assert status == 200, (path, status, doc)

    def press(self, hold_ms: int) -> None:
        self.post("/debug/button", hold_ms=hold_ms)

    def window(self, seconds: int) -> None:
        self.post("/debug/ap-window", s=seconds)

    def min_free_heap(self) -> int:
        status, _, doc = self.request("GET", "/debug/stats")
        assert status == 200, (status, doc)
        return doc["heap"]["min_free"]


@contextlib.contextmanager
def booted(chip: str, image: Path, workdir: Path, name: str, *, emu_station_psk: str = CUSTOM_AP_PSK):
    nvs = nova_nvs_image(workdir, name, ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", ""],
                         secrets={"ap_psk": CUSTOM_AP_PSK})
    flash = copy_with_nvs(image, workdir, name, nvs)
    emu = Emu(chip, flash, workdir / f"{name}.log", ap_password=emu_station_psk, timeout_s=600)
    unit = Unit(emu)
    try:
        unit.seen(ADDRESS, timeout_s=90)
        status, _, doc = unit.request("POST", "/api/v1/auth/login", body=json.dumps({"pin": TEST_PIN}).encode(),
                                      auth=False, timeout=60)
        assert status == 200, (status, doc)
        unit.auth = {"Authorization": f"Bearer {doc['token']}"}
        yield unit
    finally:
        text = emu.stop()
        _assert_no_secret(text, CUSTOM_AP_PSK, ESP_EMU_PSK)


def _no_restart(unit: Unit) -> None:
    assert unit.log().count(BANNER) == 1, "the unit restarted"


# --- 1.3: the gesture and its feedback ------------------------------------------------------------------------------

def test_scenario_a_tap_does_nothing_and_the_stages_show(image, chip, workdir):
    """A tap does nothing. A long hold goes through both stages; its release arms the reset, which is forgotten
    15 s later without a second hold. Neither opens the access point, resets or restarts anything. The display's
    second line carries each prompt."""
    with booted(chip, image, workdir, "stages") as unit:
        # Nova's own text on the controller's display: the prompts have no place on the controller's.
        status, _, doc = unit.request("PUT", "/api/v1/installer/display-text",
                                      body=json.dumps({"display_text": "en", "off_at_rest": False}).encode())
        assert status == 200, (status, doc)
        unit.press(500)
        time.sleep(3)
        assert not unit.times("button: stage"), "a tap has no stage"
        unit.press(12_000)
        access = unit.seen("button: stage Some(Access)")
        reset = unit.seen("button: stage Some(Reset)")
        confirm = unit.seen("button: stage Some(Confirm)")
        gone = unit.seen("button: stage None", timeout_s=40)
        FIGURES["stages_ms"] = {"reset_after_access": reset - access, "confirm_after_reset": confirm - reset,
                                "forgotten_after_confirm": gone - confirm}
        assert 7_800 <= reset - access <= 8_400, "Access at 2 s, Reset at 10 s"
        assert 14_800 <= gone - confirm <= 15_400, "the arming lasts 15 s from the release"
        for prompt in ("Release: Wi-Fi", "Release: reset", "Hold 3 s: erase"):
            assert unit.times(prompt), f"{prompt!r} never on the display"
        for needle in (ASKED, OPENED, AP_UP, "factory reset", "erase everything"):
            assert not unit.times(needle), needle
        _no_restart(unit)


# --- 2.2: the temporary access --------------------------------------------------------------------------------------

def test_scenario_physical_access_with_the_station_connected(image, chip, workdir):
    """The access point comes up beside the station with the custom password, the station reconnects and stays, a
    second request moves the end, and at the end the access point stops: nothing restarts."""
    window_s = 40
    with booted(chip, image, workdir, "access") as unit:
        unit.window(window_s)
        unit.press(3_000)
        asked = unit.seen(ASKED)
        up = unit.seen(AP_UP)
        reconnected = unit.seen(CONNECTED, 2)
        FIGURES["access"] = {"release_to_ap_up_ms": up - asked, "station_connected_again_ms": reconnected - asked}
        assert up - asked <= 10_000
        # esp-emu's station joins with the password in force, and the requests go through the access point from
        # then on. A protected route still wants the session there, and a session still reaches it.
        time.sleep(3)
        status, _, doc = unit.request("GET", "/api/v1/installer/system", auth=False)
        assert status == 401, (status, doc)
        status, _, doc = unit.request("GET", "/api/v1/installer/system")
        assert status == 200, (status, doc)
        assert unit.host == AP_ADDRESS, "the requests never reached the access point"
        status, _, doc = unit.request("GET", "/api/v1/info")
        assert status == 200 and doc["network"]["station"] and doc["network"]["access_point"], (status, doc)
        time.sleep(10)
        unit.press(3_000)
        again = unit.seen(OPENED, 2)
        closed = unit.seen(STATION_ONLY, 2, timeout_s=90)
        back = unit.seen(CONNECTED, 3)
        FIGURES["access"] |= {"closed_after_second_request_ms": closed - again,
                              "station_connected_after_end_ms": back - closed,
                              "min_free_heap": unit.min_free_heap()}
        assert (window_s - 1) * 1000 <= closed - again <= (window_s + 2) * 1000, "the end moved to the second request"
        assert unit.times(AP_UP) == [up], "the access point was never restarted"
        status, _, doc = unit.request("GET", "/api/v1/info")
        assert status == 200, (status, doc)
        assert doc["network"]["access_point"] is None and doc["network"]["station"], doc["network"]
        _no_restart(unit)


def test_scenario_the_default_password_fails(image, chip, workdir):
    """With a custom access-point password in force, a station that offers the default one cannot join the access
    point opened from the board: the requests never go through it."""
    with booted(chip, image, workdir, "default-psk", emu_station_psk=DEFAULT_AP_PSK) as unit:
        unit.press(3_000)
        unit.seen(AP_UP)
        unit.seen(CONNECTED, 2)
        time.sleep(20)
        status, _, doc = unit.request("GET", "/api/v1/info")
        assert status == 200 and doc["network"]["access_point"]["clients"] == 0, (status, doc)
        assert unit.host == STATION and not unit.times(JOINED), "a station with the default password joined"
        status, _, doc = http_request(unit.emu.port, "GET", "/api/v1/info", host=AP_ADDRESS)
        assert status == 403, "hostfwd reaches the access point: its station joined"
        _no_restart(unit)


def test_scenario_scan_under_way(image, chip, workdir):
    """A request that arrives during a scan waits for it: the scan answers normally, then the access point comes
    up. The release is aimed into the scan (about 0.5 s on esp-emu) and tried again until the log shows that it
    fell inside."""
    scan_line = re.compile(r"wifi: scan ok in (\d+) ms")
    with booted(chip, image, workdir, "scan") as unit:
        unit.window(5)
        hold_s, lead_s = 3.0, 0.25
        for attempt in range(1, 9):
            asked_before, ups_before = len(unit.times(ASKED)), len(unit.times(AP_UP))
            scans_before = len(unit.times("wifi: scan ok"))
            unit.press(int(hold_s * 1000))
            time.sleep(hold_s - lead_s)
            answer: dict = {}
            try:
                status, _, doc = http_request(unit.emu.port, "POST", "/api/v1/installer/wifi-scan",
                                              host=unit.host, headers={**JSON, **unit.auth}, body=b"{}", timeout=30)
                answer = {"status": status, "doc": doc}
            except Exception as e:  # recorded: a lost answer is the failure this test looks for
                answer = {"error": type(e).__name__}
            asked = unit.seen(ASKED, asked_before + 1)
            up = unit.seen(AP_UP, ups_before + 1)
            done = [(ms, int(m[1])) for ms, msg in _lines(unit.log()) if (m := scan_line.match(msg))][scans_before:]
            inside = [(end, took) for end, took in done if end - took <= asked <= end]
            print(f"attempt {attempt}: asked {asked}, scan {done}, up {up}, answer {answer.get('status', answer)}")
            if inside:
                end, took = inside[0]
                assert up - end >= 500, "the radio changed before the scan's answer could leave"
                assert answer.get("status") == 200 and answer["doc"]["networks"], answer
                FIGURES["scan"] = {"attempt": attempt, "scan_ms": took, "asked_before_scan_end_ms": end - asked,
                                   "ap_up_after_scan_end_ms": up - end}
                break
            # Aim again: earlier when the release came before the scan, later when after it.
            if done:
                end, took = done[0]
                lead_s += (asked - (end - took // 2)) / 1000
                lead_s = min(max(lead_s, -1.0), hold_s - 0.5)
            # Let the window end and the station come back before the next try.
            unit.seen(STATION_ONLY, attempt + 1)
            unit.seen(CONNECTED, 2 * attempt + 1)
            time.sleep(3)
        else:
            pytest.fail("the release never fell inside a scan")
        _no_restart(unit)


class SlowUpload:
    """An upload that goes on, 4 KiB every second, until it is stopped (the unit refuses a stall of 10 s)."""

    def __init__(self, unit: Unit, image: Path):
        data = image.read_bytes()
        self.data = data
        self.sock = socket.create_connection(("127.0.0.1", unit.emu.port), timeout=30)
        pin = base64.b64encode(TEST_PIN.encode()).decode()
        self.sock.sendall((f"POST /api/v1/installer/firmware HTTP/1.1\r\nHost: {unit.host}\r\n"
                           f"Authorization: {unit.auth['Authorization']}\r\nNova-Installer-Pin: {pin}\r\n"
                           f"Content-Type: application/octet-stream\r\nContent-Length: {len(data)}\r\n\r\n").encode())
        self.sent = 0
        self.error: str | None = None
        self.done = threading.Event()
        self.thread = threading.Thread(target=self._send, daemon=True)
        self.thread.start()

    def _send(self) -> None:
        try:
            while not self.done.is_set() and self.sent < len(self.data):
                self.sock.sendall(self.data[self.sent:self.sent + 4096])
                self.sent += 4096
                self.done.wait(1.0)
        except OSError as e:
            self.error = str(e)

    def stop(self) -> None:
        self.done.set()
        self.thread.join(timeout=10)
        self.sock.close()


def _progress(unit: Unit) -> int:
    status, _, doc = unit.request("GET", "/api/v1/state")
    assert status == 200 and doc.get("firmware_update"), (status, doc)
    return doc["firmware_update"]["received_bytes"]


def test_scenario_upload_under_way(image, chip, workdir):
    """A request during an upload is ignored: the radio does not change, also after the upload, and the upload
    goes on."""
    app = image.with_name(image.name.replace(".merged.bin", ".bin"))
    with booted(chip, image, workdir, "upload") as unit:
        upload = SlowUpload(unit, app)
        try:
            unit.seen("ota: upload", timeout_s=30)
            before = _progress(unit)
            unit.press(3_000)
            unit.seen(IGNORED)
            time.sleep(8)
            after = _progress(unit)
            assert after > before and upload.error is None, (before, after, upload.error)
        finally:
            upload.stop()
        time.sleep(35)  # past the age at which a kept request would be dropped
        for needle in (OPENED, AP_UP, ASKED):
            assert not unit.times(needle), needle
        assert len(unit.times(STATION_ONLY)) == 1 and "station lost" not in unit.log()
        _no_restart(unit)


def test_scenario_end_during_an_upload_waits(image, chip, workdir):
    """The end of the access falls during an upload: the access point stays, and stops once the upload is over."""
    app = image.with_name(image.name.replace(".merged.bin", ".bin"))
    window_s = 15
    with booted(chip, image, workdir, "upload-end") as unit:
        unit.window(window_s)
        unit.press(3_000)
        opened = unit.seen(OPENED)
        unit.seen(AP_UP)
        unit.seen(CONNECTED, 2)
        time.sleep(3)
        unit.request("GET", "/api/v1/info")  # which side hostfwd reaches now
        upload = SlowUpload(unit, app)
        try:
            unit.seen("ota: upload", timeout_s=30)
            time.sleep(window_s + 5)
            held_at = unit.times("")[-1]
            before = _progress(unit)
            assert len(unit.times(STATION_ONLY)) == 1, "the radio changed during the upload"
            time.sleep(5)
            assert _progress(unit) > before and upload.error is None, upload.error
            assert len(unit.times(STATION_ONLY)) == 1, "the radio changed during the upload"
        finally:
            upload.stop()
        closed = unit.seen(STATION_ONLY, 2, timeout_s=60)
        unit.seen(CONNECTED, 3)
        FIGURES["end_during_upload"] = {"closed_after_request_ms": closed - opened,
                                        "upload_held_past_end_ms": held_at - opened - window_s * 1000}
        _no_restart(unit)

