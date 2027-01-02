"""L2: the button of the Wi-Fi board (change `m4-physical-recovery`, design D1 to D3, tasks 1.3, 2.2, 3.2 and 3.3;
spec `network` "Temporary access from the board" and "Temporary access ends by itself", spec `physical-recovery`).

The esp32s3 test image has no button driver: `POST /debug/button {"hold_ms": n}` holds a simulated button down, and
`POST /debug/ap-window {"s": n}` shortens the 300 s of the access. Both are test hooks; the release image has
neither (`test_hooks.py`). The GPIO0 pin itself, the lights and a real phone are L3.

The gesture and the access: one esp-emu unit per test, without relay or simulator: a claimed unit whose stored network is esp-emu's `myssid`,
with a custom access-point password that esp-emu's station uses to join the firmware's own access point. What this
shows is the emulated radio only. Switched on by NOVA_L2_NETWORK=1 (ci-run.sh sets it for `nova` images), esp32s3
only. Logs and `figures.json` in `artifacts/board-button/`.

The reset (group 3): one unit per test on the full chain of `test_reset.chain_unit`, whose switches it needs too. A
real controller, its hidden faults and a relay that is welded are L1 and L3.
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
import urllib.request
from pathlib import Path

import pytest

from console_support import sim
from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import AP_ADDRESS, STATION, Emu, chip, http_request, image, wait_until  # noqa: F401
from test_network import CUSTOM_AP_PSK, DEFAULT_AP_PSK, ESP_EMU_PSK, _assert_no_secret, _lines
from test_reset import CHARGE_WAIT_S, _assert_fresh, _offset_of, _relay_cmds_from, _wait_reboot, chain_unit
from test_smoke_chain import _control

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
RESET_STARTED = "button: factory reset started"
RESET_REFUSED = "button: factory reset refused"
RESET_ACCEPTED = "button: factory reset accepted, erase ordered"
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

    def reset_gesture(self) -> None:
        """12 s, then 3 s once the prompt to confirm shows; over when the unit has said what it does of it. Made again
        once when it says nothing: a host that stalls the emulator for over 500 ms cancels a gesture, by design."""
        def verdicts() -> int:
            return len(self.times(RESET_STARTED)) + len(self.times(RESET_REFUSED))
        before = verdicts()
        for last in (False, True):
            confirms, idles = (len(self.times(f"button: stage {s}")) for s in ("Some(Confirm)", "None"))
            self.press(12_000)
            try:
                self.seen("button: stage Some(Confirm)", confirms + 1, timeout_s=30)
                self.press(3_000)
                self.seen("button: stage None", idles + 1, timeout_s=30)
                wait_until(lambda: verdicts() > before, timeout_s=5, what="a verdict on the reset gesture", step_s=0.2)
                return
            except AssertionError:
                if last:
                    raise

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
        assert status == 200 and doc["network"]["access_point"], (status, doc)
        # The emulator reports no client: the side that `hostfwd` reaches tells whether its station joined.
        assert unit.host == STATION, "a station with the default password joined"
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
                # The 500 ms left for the answer, then the radio change: about 460 ms by itself the first time (962 ms
                # measured, and a bound of 500 ms would pass without the grace), 1 ms the next ones (501 ms measured).
                assert up - end >= (900 if attempt == 1 else 490), "the radio changed before the scan's answer could leave"
                assert answer.get("status") == 200 and answer["doc"]["networks"], answer
                FIGURES["scan"] = {"attempt": attempt, "scan_ms": took, "asked_before_scan_end_ms": end - asked,
                                   "ap_up_after_scan_end_ms": up - end}
                break
            # Aim again: send the request earlier when the release came before the scan, later when after it. By 0.5 s
            # at most: the radio change can hold a request back for seconds, which tells nothing of the next one.
            if done:
                end, took = done[0]
                lead_s += min(max((end - took // 2 - asked) / 1000, -0.5), 0.5)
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


# --- the reset of a board alone (m6-reset-without-controller) ---------------------------------------------------------

def test_scenario_board_without_a_controller(image, chip, workdir):
    """No relay and no simulator: no controller ever answers. The gesture erases everything, and the unit restarts as
    a new one, on its own access point with the default password, which esp-emu's station then joins."""
    with booted(chip, image, workdir, "alone", emu_station_psk=DEFAULT_AP_PSK) as unit:
        unit.seen("Link(Down)")
        unit.reset_gesture()
        unit.seen(RESET_ACCEPTED, timeout_s=15)
        unit.seen("config: factory reset complete")
        unit.seen(BANNER, 2)
        unit.seen(AP_UP)
        status, _, doc = unit.request("POST", "/api/v1/auth/login", body=json.dumps({"pin": TEST_PIN}).encode(),
                                      auth=False)
        assert status == 409 and doc["error"]["code"] == "pin_not_set", (status, doc)


# --- group 3: the reset ---------------------------------------------------------------------------------------------

chain = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1" or os.environ.get("NOVA_L2_CONTROL") != "1",
                           reason="NOVA_L2_HTTP or NOVA_L2_CONTROL not set")
MEASUREMENTS = "/api/v1/inputs/measurements"
INPUT_TOKEN = "/api/v1/installer/input-token"
RFID = "/api/v1/installer/rfid"
HISTORY = "/api/v1/history"
NEW_PIN = "135790"


class ChainUnit(Unit):
    """A unit of `chain_unit`, with the requests and the console of [`Unit`]."""

    def __init__(self, unit: dict):
        self.chain = unit
        self.port = unit["port"]
        self.auth = unit["auth"]
        self.host = unit["host"]
        self.emu = self  # the port that the requests and the upload use

    def log(self) -> str:
        return self.chain["emu_log"].read_text(errors="replace")

    def ask(self, method: str, path: str, body: dict | None = None, *, token: str | None = None, auth: bool = True):
        """(status, document, error code) of one request, with the session or `token`."""
        before = self.auth
        try:
            if token is not None:
                self.auth = {"Authorization": f"Bearer {token}"}
            status, _, doc = self.request(method, path, body=b"" if body is None else json.dumps(body).encode(),
                                          auth=auth, timeout=40)
        finally:
            self.auth = before
        return status, doc, ((doc or {}).get("error") or {}).get("code")

    def ok(self, method: str, path: str, body: dict | None = None):
        status, doc, _ = self.ask(method, path, body)
        assert status == 200, (method, path, status, doc)
        return doc

    def state(self) -> dict:
        return self.ok("GET", "/api/v1/state")

    def uptime_ms(self) -> int:
        return self.ok("GET", "/debug/stats")["uptime_ms"]

    def status(self, kind: str, timeout_s: float = 60) -> None:
        wait_until(lambda: self.state()["status"]["kind"] == kind, timeout_s=timeout_s, what=f"status {kind}",
                   step_s=0.5)

    def commands(self, start: int) -> list[str]:
        """Nova's commands to the controller from `start` of the relay's log."""
        return _relay_cmds_from(self.chain, start)

    def relay_len(self) -> int:
        return len(self.chain["relay_log"].read_text(errors="replace"))

    def refuses_the_reset(self, reason: str) -> None:
        """The gesture is made in full, and refused at once for `reason`."""
        refusals, started = len(self.times(RESET_REFUSED)), len(self.times(RESET_STARTED))
        self.reset_gesture()
        self.seen(RESET_REFUSED, refusals + 1, timeout_s=10)
        line = [msg for _, msg in _lines(self.log()) if RESET_REFUSED in msg][-1]
        assert f"({reason})" in line, line
        assert len(self.times(RESET_STARTED)) == started, "mode Off was queued"


@chain
def test_scenario_forgotten_password(image, workdir):
    """A claimed unit in use: a charge in the history and on the meter, two badges, an input token. The reset gesture
    with nothing plugged in, and no request. Mode Off, the proof, the erase of everything, the restart. Then the
    former PIN, session and input token do nothing, and with a vehicle that asks for charge no `$FE` goes until the
    first setup is made again; badges, history and meter are empty."""
    with chain_unit(image, workdir / "reset", emu_timeout="1200s", nvs_args=("--rfid", "free"), limit_ma=80_000, phases=3,
                    access_point=True) as chained:
        unit = ChainUnit(chained)
        sim_rate(chained, 80)
        wait_until(lambda: unit.state()["energy"]["session_wh"] >= 110, timeout_s=CHARGE_WAIT_S, what="110 Wh",
                   step_s=0.5)
        sim(chained, "/api/ev/stop_charge")
        sim(chained, "/api/ev/disconnect")
        unit.seen("history: session stored", timeout_s=150)
        unit.status("disconnected")
        token = wait_until(lambda: unit.ask("POST", INPUT_TOKEN, {"action": "issue", "current_pin": TEST_PIN})[1].get("token"),
                           timeout_s=120, what="an input token", step_s=2)
        assert unit.ask("POST", MEASUREMENTS, {"grid_power_w": 1}, token=token)[2] == "invalid_field", "the token works"
        assert len(unit.ok("GET", RFID)["badges"]) == 2
        assert len(unit.ok("GET", HISTORY)["energy_wh"]) == 1
        assert unit.state()["energy"]["total_wh"] >= 110

        banners, console_from, relay_from = unit.log().count(BANNER), len(unit.log()), unit.relay_len()
        unit.reset_gesture()
        started, accepted = unit.seen(RESET_STARTED), unit.seen(RESET_ACCEPTED, timeout_s=15)
        _wait_reboot(chained, banners)
        console = unit.log()[console_from:]
        order = [_offset_of(console, line) for line in (RESET_STARTED, RESET_ACCEPTED,
                                                        "config: factory reset complete", BANNER)]
        assert order == sorted(order), order
        FIGURES["reset"] = {"accepted_after_start_ms": accepted - started}
        _assert_fresh(chained, relay_from)

        old_session = unit.auth
        status, doc, code = unit.ask("POST", "/api/v1/auth/login", {"pin": TEST_PIN}, auth=False)
        assert (status, code) == (409, "pin_not_set"), (status, doc)
        assert unit.ask("POST", MEASUREMENTS, {"grid_power_w": 1}, token=token)[2] == "unauthorized"
        # A vehicle asks for charge, for longer than the 30 s that Nova waits before a start.
        sim(chained, "/api/ev/connect")
        sim(chained, "/api/ev/request_charge")
        plugged_ms = unit.uptime_ms()
        wait_until(lambda: unit.uptime_ms() >= plugged_ms + 45_000, timeout_s=150, what="45 s of the unit's time", step_s=2)
        assert "FE" not in unit.commands(relay_from), "a charge was asked before the first setup"

        unit.auth = {}
        unit.ok("POST", "/api/v1/auth/pin", {"new_pin": NEW_PIN})
        status, doc, code = unit.ask("POST", "/api/v1/auth/login", {"pin": TEST_PIN})
        assert (status, code) == (401, "wrong_pin"), (status, doc)
        unit.auth = old_session
        assert unit.ask("GET", INPUT_TOKEN)[0] == 401, "a session of before the reset"
        session = unit.ask("POST", "/api/v1/auth/login", {"pin": NEW_PIN}, auth=False)[1]["token"]
        unit.auth = {"Authorization": f"Bearer {session}"}
        assert unit.ok("GET", INPUT_TOKEN) == {"configured": False}
        assert unit.ask("POST", MEASUREMENTS, {"grid_power_w": 1}, token=token)[2] == "unauthorized"
        assert unit.ok("GET", RFID)["badges"] == []
        assert unit.ok("GET", HISTORY)["energy_wh"] == []
        assert unit.state()["energy"]["total_wh"] == 0
        assert "FE" not in unit.commands(relay_from), "a charge was asked before the commissioning"

        unit.ok("PUT", "/api/v1/installer/limits", {"max_current_ma": 16_000, "phases": 1})
        # The controller sleeps since the Off of the reset, and the new unit does not know why: as after the HTTP reset,
        # it holds a user pause until someone resumes (`charge-control`).
        wait_until(lambda: unit.state()["status"].get("paused_by") == "user_pause" and unit.state()["link"] == "up",
                   timeout_s=30, what="the pause kept after the commissioning")
        assert "FE" not in unit.commands(relay_from), "a charge was asked before the resume"
        unit.ok("POST", "/api/v1/commands/resume", {})
        unit.status("charging", CHARGE_WAIT_S)
        assert "FE" in unit.commands(relay_from)
        for secret in (TEST_PIN, NEW_PIN, token):
            assert secret not in unit.log(), "a secret on the console"


def sim_rate(chained: dict, amps: int) -> None:
    """The current that the simulated vehicle takes."""
    request = urllib.request.Request(f"http://127.0.0.1:{chained['sim_http']}/api/ev/max_rate", method="POST",
                                     data=json.dumps({"amps": amps}).encode(), headers=JSON)
    with urllib.request.urlopen(request, timeout=10) as answer:
        assert answer.status == 200, answer.status


@chain
def test_scenario_reset_refused(image, workdir):
    """The gesture while a vehicle charges, while it sleeps connected in mode Off, with the link down, and during an
    upload: refused each time with its reason, no `$FS` or mode change of its own, nothing erased. Nothing comes later
    either: not when the vehicle leaves, the link is back or the upload is over. The unit works on, and a gesture made
    then with nothing in the way is taken."""
    app = image.with_name(image.name.replace(".merged.bin", ".bin"))
    with chain_unit(image, workdir / "refused", emu_timeout="1200s") as chained:
        unit = ChainUnit(chained)
        unit.status("charging", CHARGE_WAIT_S)
        relay_from = unit.relay_len()
        unit.refuses_the_reset("NotUnpluggedAtRest")
        time.sleep(3)
        assert unit.state()["status"]["kind"] == "charging" and unit.state()["mode"] == "normal"
        assert "FS" not in unit.commands(relay_from), "the charge was stopped"

        unit.ok("POST", "/api/v1/commands/mode", {"mode": "off"})
        wait_until(lambda: "FS" in unit.commands(relay_from), timeout_s=20, what="the pause")
        time.sleep(3)
        assert unit.state()["vehicle_connected"] is True
        unit.refuses_the_reset("NotUnpluggedAtRest")
        unit.ok("POST", "/api/v1/commands/mode", {"mode": "normal"})

        # The vehicle leaves: the gestures above do not come back.
        sim(chained, "/api/ev/disconnect")
        wait_until(lambda: unit.state()["vehicle_connected"] is False, timeout_s=60, what="nothing plugged in")
        time.sleep(15)

        # Long enough for the link to go down, for the gesture (18 s) and its refusal.
        downs, ups = len(unit.times("Link(Down)")), len(unit.times("Link(Up)"))
        assert _control(chained["relay_ctl"], "cut 75") == "ok"
        unit.seen("Link(Down)", downs + 1, timeout_s=45)
        unit.refuses_the_reset("LinkNotUp")
        assert len(unit.times("Link(Up)")) == ups, "the link came back before the refusal"
        unit.seen("Link(Up)", ups + 1, timeout_s=90)
        time.sleep(15)

        relay_from = unit.relay_len()
        upload = SlowUpload(unit, app)
        try:
            unit.seen("ota: upload", timeout_s=30)
            before = _progress(unit)
            unit.refuses_the_reset("Busy")
            assert _progress(unit) > before and upload.error is None, upload.error
        finally:
            upload.stop()
        time.sleep(15)

        for needle in (RESET_STARTED, RESET_ACCEPTED, "factory reset complete", "restart: "):
            assert not unit.times(needle), needle
        assert unit.state()["mode"] == "normal"
        assert unit.ok("GET", "/api/v1/installer/limits")["max_current_ma"] == 16_000
        unit.ok("POST", "/api/v1/commands/permanent-limit", {"limit_ma": 10_000})
        _no_restart(unit)

        # Nova ends the pause of the upload 30 s after it: that `$FE` must not fall within the last gesture.
        wait_until(lambda: "FE" in unit.commands(relay_from), timeout_s=60, what="the end of the upload's pause")
        banners, relay_from = unit.log().count(BANNER), unit.relay_len()
        unit.reset_gesture()
        unit.seen(RESET_ACCEPTED, timeout_s=15)
        _wait_reboot(chained, banners)
        _assert_fresh(chained, relay_from)
