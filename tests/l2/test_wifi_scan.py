"""L2: the Wi-Fi scan and the network view of `GET /api/v1/info` (change `m1-web-ui`, tasks 3.1, 3.2, 3.3 and the scan
rows of 3.5; design D10; specs `network` "The station interface runs whenever the access point is up", "A Wi-Fi scan
leaves the radio policy unchanged", "A scan keeps the setup client associated", `local-api` "Info reports the
controller firmware and the network", "Installer Wi-Fi scan", "A busy or failed scan is refused without waiting").

Three units, all on esp-emu with its soft AP `myssid` (L2 evidence only: emulated Wi-Fi, no real station, no real
channel behaviour; the scan's 481 ms is esp-emu's constant, not a radio figure, and a phone's behaviour is L3, tasks
10.7 and 9.2):
- `nossid_unit`: a claimed unit with no stored SSID, its own access point up with the default password, esp-emu's
  station joined to it (`--wifi-fw-ap-password`), reached through the access point's address;
- `absent_unit`: a stored SSID that is not on the air, so the station keeps trying to connect (backoff 1, 2, 4, 8,
  10 s) for the 60 s before the access point comes up;
- `charging_unit`: `test_reset.chain_unit`, the full chain with a vehicle charging at 16 A, a stored network (esp-emu's
  `myssid`, connected) and an installer session; 12 scans, as soon as the 3 s spacing allows, with the relay's frame log
  and `/debug/stats` compared with the same window without scans.

Switched on by NOVA_L2_HTTP=1 (the chain unit also needs NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1), esp32s3 only.
Logs and `figures.json` in `artifacts/wifi-scan/`.
"""
import json
import os
import re
import time
from pathlib import Path

import pytest

from margins import BUSY_SLACK_S
from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_hooks import JSON_CT
from test_http import (AP_ADDRESS, DEFAULT_AP_PSK, HOSTNAME, STATION, Emu, _info_ok, chip, http_request,  # noqa: F401
                       http_request_retry, image, wait_until)
from test_reset import CHARGE_WAIT_S, _state, chain_unit
from test_smoke_chain import _control, _relay_events

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

JSON = {"Content-Type": "application/json"}
SCAN = "/api/v1/installer/wifi-scan"
# The scan gate (design D10): spacing after a scan, bound of a scan.
SPACING_S = 3.0
# esp-emu's own access point.
EMU_AP = "myssid"
# One line per scan (`wifi.rs` `serve_scan`): `ok`, `too soon`, `driver error` or `timed out`.
LOG_SCAN = re.compile(r"wifi: scan ok in (\d+) ms, (\d+) networks")
FIGURES: dict = {}


def _dir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "wifi-scan"
    base.mkdir(parents=True, exist_ok=True)
    return base


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = _dir()
    for old in base.iterdir():
        if old.is_file():
            old.unlink()
    return base


def _login(port: int, host: str) -> dict:
    status, _, doc = http_request_retry(port, "POST", "/api/v1/auth/login", host=host, headers=JSON,
                                        body=json.dumps({"pin": TEST_PIN}).encode(), timeout=30)
    assert status == 200, (status, doc)
    return {"Authorization": f"Bearer {doc['token']}"}


def scan(port: int, auth: dict | None, host: str = STATION, *, retry: bool = False):
    """(status, headers, doc, seconds) of one `POST wifi-scan`."""
    send = http_request_retry if retry else http_request
    began = time.monotonic()
    status, headers, doc = send(port, "POST", SCAN, host=host, headers={**JSON, **(auth or {})}, body=b"{}", timeout=30)
    return status, headers, doc, time.monotonic() - began


def info(port: int, host: str = STATION) -> dict:
    status, _, doc = http_request_retry(port, "GET", "/api/v1/info", host=host)
    assert status == 200, (status, doc)
    return doc


def _log(emu) -> str:
    return emu.log.read_text(errors="replace") if hasattr(emu, "log") else emu["emu_log"].read_text(errors="replace")


# --- a unit with no stored SSID -----------------------------------------------------------------------------------

@pytest.fixture(scope="module")
def nossid_unit(image, chip, workdir):
    nvs = nova_nvs_image(workdir, "nossid", [])
    flash = copy_with_nvs(image, workdir, "nossid", nvs)
    emu = Emu(chip, flash, workdir / "nossid.log", ap_password=DEFAULT_AP_PSK, timeout_s=400)
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        yield {"emu": emu, "port": emu.port, "auth": _login(emu.port, AP_ADDRESS)}
    finally:
        emu.stop()


def test_scenario_fresh_unit(nossid_unit):
    """Spec `network` "Fresh unit": no stored SSID, so the radio runs the access point AND an idle station, and no
    station connection attempt is made (the radio log, AP+STA); the emulated client associates and stays associated
    for 20 s (no `AP client left`, the client count 1 in `info`)."""
    emu, port = nossid_unit["emu"], nossid_unit["port"]
    text = emu.log.read_text(errors="replace")
    assert re.search(r"wifi: access point '[^']+' up \(WPA2\), station idle", text), text[-2000:]
    assert "wifi: station network stored: false" in text
    time.sleep(20)
    text = emu.log.read_text(errors="replace")
    assert "station connecting" not in text, "an idle station made a connection attempt"
    assert re.search(r"wifi: AP client joined \(1 associated\)", text), "the emulated station never joined the access point"
    assert "AP client left" not in text, "the associated client was dropped"
    assert "wifi: station only" not in text and text.count("access point '") == 1, "the radio mode changed"
    network = info(port, AP_ADDRESS)["network"]
    assert network["station"] is None, network
    assert network["access_point"] == {"ssid": re.search(r"access point '([^']+)'", text).group(1), "clients": 1}, network


def test_scenario_scan_on_a_unit_with_no_stored_ssid(nossid_unit):
    """The scan through the access point of a unit with no stored SSID: 200 with the emulator's access point, the radio
    mode unchanged before, during and after, no connection attempt, and the associated emulated client is not
    disassociated (no `AP client left`, the console shows no `AccessPointStationDisconnected`)."""
    emu, port, auth = nossid_unit["emu"], nossid_unit["port"], nossid_unit["auth"]
    before = emu.log.read_text(errors="replace")
    status, _, doc, took = scan(port, auth, AP_ADDRESS, retry=True)
    assert status == 200, (status, doc)
    nets = {n["ssid"]: n for n in doc["networks"]}
    assert EMU_AP in nets, doc
    assert set(nets[EMU_AP]) == {"ssid", "rssi_dbm", "open"} and -127 <= nets[EMU_AP]["rssi_dbm"] <= 0, nets
    assert nets[EMU_AP]["open"] is False, "esp-emu's access point is WPA2"
    assert len(doc["networks"]) <= 12
    # The console drains to the log file a little later than the answer.
    mine = wait_until(lambda: LOG_SCAN.findall(emu.log.read_text(errors="replace")[len(before):]), timeout_s=10,
                      what="the wifi task's scan line")
    text = emu.log.read_text(errors="replace")
    FIGURES["scan_no_ssid_ms"] = int(mine[-1][0])
    FIGURES["scan_no_ssid_http_s"] = round(took, 2)
    assert "station connecting" not in text and "AP client left" not in text and "AccessPointStationDisconnected" not in text
    assert "wifi: station only" not in text and text.count("access point '") == 1
    assert info(port, AP_ADDRESS)["network"]["access_point"]["clients"] == 1
    # The session is still answered on a fresh connection: the client stayed associated.
    assert _info_ok(port, AP_ADDRESS)


def test_scenario_scans_back_to_back(nossid_unit):
    """F-I2: refused `busy` at once for 3 s after a completed scan, then it runs."""
    port, auth = nossid_unit["port"], nossid_unit["auth"]
    time.sleep(SPACING_S + 0.5)
    status, _, doc, _ = scan(port, auth, AP_ADDRESS, retry=True)
    assert status == 200, (status, doc)
    done = time.monotonic()
    status, headers, doc, took = scan(port, auth, AP_ADDRESS, retry=True)
    assert (status, doc["error"]["code"]) == (503, "busy"), (status, doc)
    print(f"`busy` after {took:.2f} s (at once, under 1 s)")
    assert took < 1.0 + BUSY_SLACK_S, f"`busy` took {took:.2f} s"
    time.sleep(max(0.0, SPACING_S + 0.7 - (time.monotonic() - done)))
    status, _, doc, _ = scan(port, auth, AP_ADDRESS, retry=True)
    assert status == 200, (status, doc)


def test_scenario_scan_without_a_session_is_401(nossid_unit):
    port = nossid_unit["port"]
    status, _, doc, _ = scan(port, None, AP_ADDRESS, retry=True)
    assert (status, doc["error"]["code"]) == (401, "unauthorized"), (status, doc)
    status, _, doc, _ = scan(port, {"Authorization": "Bearer nope"}, AP_ADDRESS, retry=True)
    assert status == 401, (status, doc)


# --- a stored network that is not on the air -------------------------------------------------------------------

@pytest.fixture(scope="module")
def absent_unit(image, chip, workdir):
    nvs = nova_nvs_image(workdir, "absent", ["--wifi-ssid", "not-on-the-air", "--hostname", HOSTNAME,
                                             "--sntp-server", ""], secrets={"wifi_psk": "absent-net-psk-1"})
    flash = copy_with_nvs(image, workdir, "absent", nvs)
    emu = Emu(chip, flash, workdir / "absent.log", ap_password=DEFAULT_AP_PSK, timeout_s=300)
    try:
        # The station never gets an address: the unit is reached through its access point after 60 s, so poll the log.
        wait_until(lambda: "wifi: station connecting" in emu.log.read_text(errors="replace"), timeout_s=60,
                   what="the first station attempt")
        yield emu
    finally:
        emu.stop()


def _connect_starts(text: str) -> list[int]:
    """Device ms of every `station connecting` line."""
    return [int(m[1]) for m in re.finditer(r"^\s*(\d+) INFO +\S+ wifi: station connecting", text, re.M)]


def test_scenario_scan_during_a_connection_attempt(absent_unit):
    """Spec `local-api` "Scan while the station connects" (F-I10): reached over the access point (up 60 s after the
    first outage, esp-emu's station joined to it, so the next attempt is the once-a-minute one), no scan request for the
    spacing and more before the attempt, so only the attempt can make the radio busy. A scan request sent as the attempt
    starts is answered `busy` at once (an attempt of the absent network lasts 1.7 s at L2, the longest 20 s one is not
    reproducible here), the radio is not asked to scan (the log has no scan line for it), and the attempts go on at
    the policy's own times: the next one is a minute after the failed one, as without any scan."""
    emu = absent_unit
    wait_until(lambda: "wifi: access point" in emu.log.read_text(errors="replace"), timeout_s=120,
               what="the access point (60 s after the first outage)")
    wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=60, what="HTTP over the access point")
    auth = _login(emu.port, AP_ADDRESS)
    # A normal scan first, between attempts.
    status, _, doc, _ = scan(emu.port, auth, AP_ADDRESS, retry=True)
    assert status == 200, (status, doc)
    asked_at = time.monotonic()
    seen = len(_connect_starts(emu.log.read_text(errors="replace")))
    # The once-a-minute attempt is next; wait for it (host time up to 90 s) in silence, then ask at once.
    wait_until(lambda: len(_connect_starts(emu.log.read_text(errors="replace"))) > seen, timeout_s=90, step_s=0.1,
               what="the next station attempt")
    quiet_s = time.monotonic() - asked_at
    assert quiet_s > 10, f"the attempt came {quiet_s:.1f} s after the last scan, the spacing could explain a busy"
    answers = []
    for _ in range(3):
        status, _, doc, took = scan(emu.port, auth, AP_ADDRESS, retry=True)
        answers.append((status, (doc or {}).get("error", {}).get("code"), round(took, 2)))
    print(f"scan answers during a connection attempt: {answers}")
    FIGURES["connect_attempt_answers"] = answers
    assert answers[0][:2] == (503, "busy") and all(a[2] < 1.0 + BUSY_SLACK_S for a in answers if a[0] == 503), answers
    # No scan of the radio ran during the attempt: the scan lines are the earlier one only.
    wait_until(lambda: "station connect failed" in emu.log.read_text(errors="replace").split("wifi: access point")[-1],
               timeout_s=30, what="the attempt to end")
    text = emu.log.read_text(errors="replace")
    after_ap = text.split("wifi: access point")[-1]
    assert len(LOG_SCAN.findall(after_ap)) == 1 + sum(1 for a in answers if a[0] == 200), (answers, after_ap)
    starts = _connect_starts(text)
    gap_s = (starts[-1] - starts[-2]) / 1000
    assert 59 <= gap_s <= 66, f"the policy's once-a-minute attempts moved: {starts[-3:]}"
    assert "AP client left" not in after_ap


# --- the chain unit: a charge, the stored network connected --------------------------------------------------------

@pytest.fixture(scope="module")
def charging_unit(workdir):
    image = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    with chain_unit(image, workdir / "chain", emu_timeout="900s") as unit:
        wait_until(lambda: _state(unit["port"])["status"]["kind"] == "charging", timeout_s=CHARGE_WAIT_S,
                   what="the charge to start", step_s=2)
        yield unit


def test_scenario_scan_with_a_stored_network(charging_unit):
    """The station is connected to esp-emu's network: `info.network.station` carries the SSID, an address in
    10.0.2.0/24 and a signal within -127..0, `info.controller` the controller's `$GV` strings, and the scan returns the
    emulator access point without touching the connection (the station address is unchanged and answers after)."""
    port, auth = charging_unit["port"], charging_unit["auth"]
    doc = wait_until(lambda: (lambda i: i if i["controller"] and i["network"]["station"] else None)(info(port)),
                     timeout_s=40, what="the controller strings and the station's signal in info")
    station = doc["network"]["station"]
    assert station["ssid"] == EMU_AP and re.fullmatch(r"10\.0\.2\.\d+", station["ipv4"]), station
    assert -127 <= station["rssi_dbm"] <= 0, station
    assert doc["network"]["access_point"] is None, "no access point while the station is connected"
    assert doc["controller"]["firmware"] and doc["controller"]["rapi"], doc["controller"]
    assert "wifi: station only" in charging_unit["emu_log"].read_text(errors="replace")
    status, _, answer, took = scan(port, auth)
    assert status == 200, (status, answer)
    assert EMU_AP in [n["ssid"] for n in answer["networks"]], answer
    FIGURES["scan_stored_network_http_s"] = round(took, 2)
    assert info(port)["network"]["station"]["ipv4"] == station["ipv4"]
    assert "station lost" not in charging_unit["emu_log"].read_text(errors="replace")


def _window(unit, seconds: float, scans: int):
    """One window of a charge: `/debug/stats-reset`, then `seconds` of guest-independent host time with `scans` scans
    (each as soon as the spacing allows) or none. Returns the figures of the window."""
    port, auth = unit["port"], unit["auth"]
    assert http_request(port, "POST", "/debug/stats-reset", headers=JSON_CT)[0] == 200
    relay_from = len(unit["relay_log"].read_text(errors="replace"))
    began = time.monotonic()
    done = []
    while len(done) < scans:
        status, _, doc, took = scan(port, auth)
        if status == 200:
            done.append(round(took, 2))
            time.sleep(SPACING_S + 0.1)
        else:
            assert (status, doc["error"]["code"]) == (503, "busy"), (status, doc)
            time.sleep(0.2)
    time.sleep(max(0.0, seconds - (time.monotonic() - began)))
    status, _, stats = http_request(port, "GET", "/debug/stats", headers=None, timeout=20)
    assert status == 200, stats
    events = _relay_events(unit["relay_log"].read_text(errors="replace")[relay_from:])
    stamps = [ms for kind, ms, _ in events if kind == "cmd"]
    pulses = [ms for kind, ms, body in events if kind == "cmd" and body == "SY"]
    gaps = lambda xs: [b - a for a, b in zip(xs, xs[1:])]  # noqa: E731
    return {"scans_s": done, "rapi_gap_worst_ms": stats["rapi"]["gap_worst_ms"],
            "round_trip_worst_ms": stats["rapi"]["round_trip_worst_ms"],
            "frame_gap_worst_ms": max(gaps(stamps), default=None), "frames": len(stamps),
            "pulse_gap_worst_ms": max(gaps(pulses), default=None), "pulses": len(pulses),
            "stuck_turns": stats["control"]["stuck_turns"], "heap_min_free": stats["heap"].get("min_free")}


def _twelve_scans(unit, key: str):
    """The measurement of `test_scenario_twelve_scans_during_a_charge`, on any layout."""

    port = unit["port"]
    time.sleep(SPACING_S + 0.5)
    relay_state = dict(kv.split("=", 1) for kv in _control(unit["relay_ctl"], "state")[3:].split())
    quiet = _window(unit, 48.0, 0)
    scanned = _window(unit, 48.0, 12)
    FIGURES[key] = {"quiet": quiet, "scanned": scanned, "hb_interval_s": relay_state["hb_interval"]}
    print(f"{key}: {json.dumps(FIGURES[key])}")
    assert len(scanned["scans_s"]) == 12
    margin = 100
    assert scanned["rapi_gap_worst_ms"] <= quiet["rapi_gap_worst_ms"] + margin, (quiet, scanned)
    assert scanned["frame_gap_worst_ms"] <= quiet["frame_gap_worst_ms"] + margin, (quiet, scanned)
    if quiet["pulse_gap_worst_ms"] is not None and scanned["pulse_gap_worst_ms"] is not None:
        assert scanned["pulse_gap_worst_ms"] <= quiet["pulse_gap_worst_ms"] + margin, (quiet, scanned)
    assert scanned["stuck_turns"] == 0
    assert _state(port)["status"]["kind"] == "charging"
    relay_text = unit["relay_log"].read_text(errors="replace")
    assert "EVENT heartbeat expired" not in relay_text


def test_scenario_twelve_scans_during_a_charge(charging_unit):
    """12 consecutive scans, each as soon as the 3 s spacing allows, during a charge: the worst RAPI gap
    (`/debug/stats`) and the worst gap between Nova's frames and between its heartbeat pulses (the relay's frame log,
    host clock) are within the figures of the same window without scans plus 100 ms; no stuck control turn, no
    `$FS`/`$FE`/`$AB`, the charge goes on. L2: the emulated radio makes a scan a 481 ms stall of the Wi-Fi task, never a
    measurement of the real radio's effect on core 0 (L3, task 10.7)."""
    _twelve_scans(charging_unit, "twelve_scans")


@pytest.fixture(scope="module")
def single_core_unit(workdir):
    """The same chain unit on the single-core layout of chips older than v3.0 (`force-single-core`, design D16): the
    scan runs on the core that also runs the control thread."""
    # `chain_unit` skips on the esp32 emu image before it looks for this esp32s3-only image.
    image = Path(os.environ.get("NOVA_L2_SINGLE_IMAGE", ""))
    with chain_unit(image, workdir / "chain-single", emu_timeout="900s") as unit:
        wait_until(lambda: _state(unit["port"])["status"]["kind"] == "charging", timeout_s=CHARGE_WAIT_S,
                   what="the charge to start", step_s=2)
        yield unit


def test_scenario_twelve_scans_during_a_charge_on_one_core(single_core_unit):
    """The same twelve scans on the single-core layout (safety review of 3.2): there the scan shares core 0 with the
    control thread, so this is the layout where a scan could delay the RAPI link or the heartbeat. Same bounds as the
    dual-core test: the worst RAPI gap, frame gap and heartbeat pulse gap within the no-scan figures plus 100 ms.
    L2 only: an emulated radio, the real one's effect on core 0 is L3 (task 10.7)."""
    _twelve_scans(single_core_unit, "twelve_scans_single_core")


@pytest.fixture(scope="module", autouse=True)
def _write_figures(workdir):
    yield
    (workdir / "figures.json").write_text(json.dumps(FIGURES, indent=2) + "\n")
