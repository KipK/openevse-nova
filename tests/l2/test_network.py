"""L2: the `wifi` task of firmware/esp32 (change m1-firmware-integration, task 4.1, design D10, spec `network`)
and the station's DHCP hostname (task 4.2, design D11) on `nvs` images, booted in esp-emu alone (no relay, no
simulator).

What esp-emu gives: its soft AP (`myssid` / `mypassword`) for the station side, and, when the firmware runs
its own soft AP, a station that joins it with `--wifi-fw-ap-password` (docs/guides/NETWORKING.md, "Firmware
running its own soft AP": open and WPA2-PSK APs, the SSID taken from the beacon, a wrong password stops the
station after three failed handshakes). So "the access point accepts only the password in force" is checked
by joining with the right password (the firmware logs `AP client joined`) and with a wrong one and with none
(no join). L2 evidence only: the emulated radio, no real station, no channel behaviour, nothing here is
hardware-verified; the phone join and the "client stays associated while the station retries" effect are L3
(task 9.2).

"Password stays private" over HTTP (task 5.2, `test_scenario_password_stays_private_over_http`): every route a
test image has, over the access point, answers without the AP password or the home Wi-Fi passphrase. The console
ring half is the `/debug/log` answer: it is the console ring of `m1-debug-console` task 4.1, grepped like every
other body of that test. The `ap_password_default` warning in the
API state is L1 (crates/config tests; here the firmware log says whether the default is in force). The AP's own
network stack and DHCP server arrived with task 5.1: `test_http.py` joins the AP and takes a lease.

On the classic ESP32 `emu` image esp-emu 1.5.0 never returns from `WifiController::new` (a PC sample shows CPU 0
idle in esp-rtos's idle hook and CPU 1 in its UART poll: the radio threads never run, consistent with the timer
wake-ups this emulator does not deliver on the classic chip, see tests/l2/ci-run.sh), so these tests run on
esp32s3 only.

Switched on by NOVA_L2_NETWORK=1 (ci-run.sh sets it for `nova` images). Logs in `artifacts/network/`.
"""
import http.client
import os
import re
import shutil
import socket
import struct
import subprocess
import time
from pathlib import Path

import pytest

import nvs_support as nv
from nvs_support import boot, copy_with_nvs, nova_nvs_image
from test_boot_state import _assert_unchanged_outside, _corrupted_image, _nvs_bytes

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_NETWORK") != "1", reason="NOVA_L2_NETWORK not set")

DEFAULT_AP_PSK = "openevse"
# Bench values, never real credentials.
CUSTOM_AP_PSK = "bench-ap-pass-7"
OWNER_WIFI_PSK = "owner-net-psk-1"
ESP_EMU_PSK = "mypassword"  # esp-emu's own public fixture
AP_UP = re.compile(r"wifi: access point '([^']+)' up \(WPA2\)")
JOINED = "wifi: AP client joined"
STATION_LEASE = "net: station address 10.0.2."
FW_LINE = re.compile(r"^\s*(\d+) (INFO|WARN|ERROR)\s+(\S+): (.*)$")


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def image() -> Path:
    path = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not path.is_file():
        _missing(f"firmware image not found: {path} (set NOVA_L2_IMAGE)")
    if shutil.which("esp-emu") is None:
        _missing("esp-emu not on PATH")
    if shutil.which("cargo") is None:
        _missing("cargo not on PATH (needed to run tools/nova-nvs)")
    return path


@pytest.fixture(scope="module")
def chip(image: Path) -> str:
    chip = os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, the wifi task never runs")
    return chip


@pytest.fixture(scope="module")
def workdir() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "network"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base


def _run(chip: str, flash: Path, log: Path, ap_password: str | None, *, timeout_s: int,
         exit_on: str | None = None, until: tuple[str, ...] = (), save_state: bool = False) -> str:
    """One esp-emu run; `ap_password` is what the emulated station uses to join the firmware's own AP. `exit_on` and
    `until`: see `nvs_support.boot`."""
    extra = ["--timeout", f"{timeout_s}s"]
    if exit_on:
        extra += ["--exit-on", exit_on]
    if ap_password is not None:
        extra += ["--wifi-fw-ap-password", ap_password]
    return boot(chip, flash, log, *extra, until=until, save_state=save_state)


# esp-emu's own notice (e.g. `[INFO  cli::run] Exit-on string '...' found in output`) can land on the end of an unfinished
# firmware line; it is not the firmware's text, so it is cut off (it once doubled a needle that it quotes).
EMU_NOTICE = re.compile(r"\[(?:TRACE|DEBUG|INFO|WARN|ERROR)\s+cli::")


def _lines(text: str) -> list[tuple[int, str]]:
    """(ms since boot, message) of every firmware log line, without an esp-emu notice glued to its end."""
    return [(int(m[1]), EMU_NOTICE.split(m[4], 1)[0]) for line in text.splitlines() if (m := FW_LINE.match(line))]


def _first_ms(text: str, needle: str) -> int:
    for ms, msg in _lines(text):
        if needle in msg:
            return ms
    raise AssertionError(f"{needle!r} not in the log:\n" + "\n".join(m for _, m in _lines(text) if "wifi" in m))


def _ap_ms(text: str) -> int:
    for ms, msg in _lines(text):
        if AP_UP.search(msg):
            return ms
    raise AssertionError("the access point never came up:\n" + "\n".join(m for _, m in _lines(text) if "wifi" in m))


# esp-emu's own output: its banner and its `[LEVEL  module] ...` host log lines. Everything else on the
# console is the chip's: ROM and bootloader prints, the firmware's log, panic output, raw prints.
EMU_HOST_LINE = re.compile(r"^\[(TRACE|DEBUG|INFO|WARN|ERROR)\s+[\w:]+\] ")
EMU_BANNER = re.compile(r"[\u2500-\u257f]")


def _console(text: str) -> str:
    """Every console line that is not esp-emu's own, whatever its format."""
    return "\n".join(line for line in text.splitlines()
                     if not EMU_HOST_LINE.match(line) and not EMU_BANNER.search(line))


def _assert_no_secret(text: str, *secrets: str) -> None:
    """None of `secrets` anywhere on the chip's console: firmware log lines, bootloader and ROM prints, panic
    output and raw prints included (not only the INFO/WARN/ERROR-formatted lines)."""
    console = _console(text)
    assert _lines(console), "no firmware line in the log"
    for secret in secrets:
        assert secret not in console, "a password is in the console log"


def _assert_access_point_is_wpa2(chip: str, flash: Path, workdir: Path, name: str, wrong: list[str | None]) -> None:
    """The access point refuses every other password and an open association: the emulated station only
    joins with the right one (the caller already saw it join)."""
    for i, other in enumerate(wrong):
        label = "open" if other == "" else "wrong"
        copy = workdir / f"{name}-{label}{i}.merged.bin"
        shutil.copyfile(flash, copy)
        text = _run(chip, copy, workdir / f"{name}-{label}{i}.log", other, timeout_s=20, exit_on=JOINED)
        assert AP_UP.search(text), f"the access point did not come up ({label})"
        assert JOINED not in text, f"a station with {label} credentials joined the access point"


# --- fresh unit ---------------------------------------------------------------------------------------------

def test_scenario_fresh_unit(image, chip, workdir):
    """No stored SSID and no stored AP password: a WPA2 access point named after the hostname is up within
    10 s with the password `openevse` (the emulated station joins with it, and with nothing else), and the
    default is reported in force (the API warning `ap_password_default` is L1, crates/config)."""
    flash = copy_with_nvs(image, workdir, "fresh", b"\xFF" * nv.nvs_row()[1])
    text = _run(chip, flash, workdir / "fresh.log", DEFAULT_AP_PSK, timeout_s=40, exit_on=JOINED)
    assert "nvs: blank at " in text
    assert "wifi: station network stored: false, AP password is the default: true" in text
    assert _ap_ms(text) <= 10_000, "the access point must be up within 10 s of boot"
    assert re.search(r"access point 'nova-[0-9a-f]{6}' up", text), "SSID = the fail-safe hostname nova-<id>"
    assert JOINED in text, "the station could not join with the default password"
    assert "station connecting" not in text, "a unit with no SSID never tries a station"
    _assert_no_secret(text, ESP_EMU_PSK)
    _assert_access_point_is_wpa2(chip, flash, workdir, "fresh", ["wrong-password-1", ""])


# --- unit switched from upstream by OTA ---------------------------------------------------------------------

def test_scenario_unit_switched_from_upstream_by_ota(image, chip, workdir):
    """An upstream ESP-IDF NVS fixture is formatted at the first boot, and after that format the access point
    comes up within 10 s with `openevse`."""
    fixture = nv.upstream_nvs(nv.nvs_row()[1])
    flash = copy_with_nvs(image, workdir, "upstream", fixture)
    text = _run(chip, flash, workdir / "upstream.log", DEFAULT_AP_PSK, timeout_s=40, exit_on=JOINED)
    format_ms = _first_ms(text, "nvs: upstream ESP-IDF NVS at 0x9000, formatting")
    ap_ms = _ap_ms(text)
    assert format_ms <= ap_ms
    assert ap_ms <= 10_000
    assert "wifi: station network stored: false, AP password is the default: true" in text
    assert JOINED in text, "the station could not join with the default password"


# --- custom AP password -------------------------------------------------------------------------------------

def test_scenario_custom_ap_password(image, chip, workdir):
    """A `provisioning` record (the password through stdin): the access point accepts the new password only,
    and the default is no longer in force (the warning `ap_password_default` is gone, L1)."""
    nvs = nova_nvs_image(workdir, "custom", [], secrets={"ap_psk": CUSTOM_AP_PSK})
    flash = copy_with_nvs(image, workdir, "custom", nvs)
    text = _run(chip, flash, workdir / "custom.log", CUSTOM_AP_PSK, timeout_s=40, exit_on=JOINED)
    assert "wifi: station network stored: false, AP password is the default: false" in text
    assert re.search(r"config: Provisioning \w+", text) and "config: Provisioning Absent" not in text
    assert _ap_ms(text) <= 10_000
    assert JOINED in text, "the station could not join with the stored password"
    _assert_no_secret(text, CUSTOM_AP_PSK)
    _assert_access_point_is_wpa2(chip, flash, workdir, "custom", [DEFAULT_AP_PSK, ""])


# --- owner's network gone -----------------------------------------------------------------------------------

def test_scenario_owners_network_gone(image, chip, workdir):
    """An `nvs` image with an SSID that does not exist: the station retries with a backoff of at most 10 s, the
    access point comes up at 60 s (password in force: the default here) with the retries going on, and once an
    emulated setup client is associated the station tries at most once per 60 s.

    The access point *stopping* when the station connects is L1 (crates/config/tests/wifi.rs
    `scenario_access_point_stops_when_the_station_connects`): esp-emu's own access point cannot be made to
    appear late. Whether an attempt drops a real client (the channel move) is L3, task 9.2."""
    nvs = nova_nvs_image(workdir, "gone", ["--wifi-ssid", "no-such-net"], secrets={"wifi_psk": OWNER_WIFI_PSK})
    flash = copy_with_nvs(image, workdir, "gone", nvs)
    text = _run(chip, flash, workdir / "gone.log", DEFAULT_AP_PSK, timeout_s=135)
    lines = _lines(text)
    assert "wifi: station network stored: true, AP password is the default: true" in text

    starts = [ms for ms, m in lines if m == "wifi: station connecting"]
    ends = [ms for ms, m in lines if m.startswith("wifi: station connect failed")]
    assert len(starts) >= 8 and len(ends) >= 7, f"attempts: {starts} failures: {ends}"
    assert "NoAccessPointFound" in text
    ap_ms = _ap_ms(text)
    assert 59_000 <= ap_ms <= 66_000, f"the access point must come up after 60 s without a station: {ap_ms} ms"
    joined_ms = _first_ms(text, JOINED)
    assert joined_ms >= ap_ms
    assert "wifi: station connected" not in text

    # Backoff: between the end of an attempt and the start of the next one, at most 10 s, as long as no client
    # is associated (the failure just before the client joined is followed by the slow retry, checked below).
    for end in ends:
        later = [s for s in starts if s > end]
        if later and end + 10_500 < joined_ms:
            assert later[0] - end <= 10_500, f"backoff above 10 s after the failure at {end} ms"
    # Backoff grows 1, 2, 4, 8, 10 s.
    gaps = [next(s for s in starts if s > e) - e for e in ends[:5]]
    assert gaps[0] <= 1_500 and gaps[3] >= 7_500 and all(g <= 10_500 for g in gaps), gaps
    # With a client associated, attempts are at least 60 s apart, counted from the last failure.
    after = [s for s in starts if s > joined_ms]
    assert after, "no station attempt after the client joined: the run was too short to see the slow retry"
    previous_end = max(e for e in ends if e < after[0])
    assert after[0] - previous_end >= 59_500, f"attempt {after[0]} ms came {after[0] - previous_end} ms after a failure"
    assert not [s for s in starts if joined_ms < s < after[0]]
    _assert_no_secret(text, OWNER_WIFI_PSK, ESP_EMU_PSK)


# --- a station that joins ------------------------------------------------------------------------------------

def test_scenario_station_joins_the_emulated_access_point_from_the_nvs_fixture(image, chip, workdir):
    """Task 2.5 carry-over: `nova-nvs provision --fixture l2` (esp-emu's myssid / mypassword) boots, joins
    esp-emu's access point and gets a lease; with a station up there is no provisioning access point."""
    nvs = nova_nvs_image(workdir, "l2", ["--fixture", "l2"])
    flash = copy_with_nvs(image, workdir, "l2", nvs)
    text = _run(chip, flash, workdir / "l2.log", None, timeout_s=40, until=(STATION_LEASE,))
    assert "wifi: station network stored: true, AP password is the default: true" in text
    assert _first_ms(text, "wifi: station connected") <= _first_ms(text, "net: station address 10.0.2.")
    assert re.search(r"net: station address 10\.0\.2\.\d+", text)
    assert not AP_UP.search(text), "a joined station never starts the provisioning access point"
    _assert_no_secret(text, ESP_EMU_PSK)


# --- DHCP hostname (task 4.2) ------------------------------------------------------------------------------

# esp-emu's own trace of each frame the radio sends, and its DHCP server's reply (host log lines, not firmware).
TX_FRAME = re.compile(r"WiFi TX DMA: .* len=(\d+) ")
DHCP_REPLY = "user-net: DHCP reply"


def _dhcp_frame_lengths(text: str) -> list[int]:
    """Length of the last frame the firmware sent before each reply of esp-emu's DHCP server: its DISCOVER, then
    its REQUEST."""
    lengths, last = [], None
    for line in text.splitlines():
        if m := TX_FRAME.search(line):
            last = int(m[1])
        elif DHCP_REPLY in line and last is not None:
            lengths.append(last)
            last = None
    return lengths


def test_scenario_hostname_sent_in_the_lease_request(image, chip, workdir, monkeypatch):
    """The station gets a lease, and its DHCP DISCOVER and REQUEST carry the stored hostname (option 12, embassy-net
    `dhcpv4-hostname`). esp-emu's DHCP server logs no option and esp-emu dumps no frame, so the check is
    differential: two units that differ only by their stored hostname are booted, and each of their two DHCP frames
    on the emulated radio (esp-emu's `WiFi TX DMA` trace) differs in length by exactly the difference of the two
    hostname lengths. The firmware log names the hostname handed to embassy-net. Not checked at L2: the option's
    code byte (embassy-net 0.9.1 `src/lib.rs` l.719-735 writes kind 12) and what a real router does with it (L3,
    task 9.5)."""
    monkeypatch.setenv("RUST_LOG", "info,esp_emu::mem::bus=trace,esp_emu::host::net_user=debug")
    short, long = "nova", "nova-garage-0123456789"
    lengths = {}
    for name in (short, long):
        case = f"hostname-{len(name)}"
        nvs = nova_nvs_image(workdir, case, ["--fixture", "l2", "--hostname", name])
        flash = copy_with_nvs(image, workdir, case, nvs)
        text = _run(chip, flash, workdir / f"{case}.log", None, timeout_s=40, exit_on=STATION_LEASE)
        # The traces of esp-emu cut the lines of the unit anywhere: its own text is what is left without them.
        unit = re.sub(r"\[(?:TRACE|DEBUG|INFO) [\w: ]+\] [^\n]*\n", "", text)
        assert f"net: DHCP hostname (option 12) {name}" in unit
        assert STATION_LEASE in unit, "no lease"  # the run ends on these words: the last digits can be missing
        frames = _dhcp_frame_lengths(text)
        assert len(frames) >= 2, f"no DISCOVER and REQUEST before the DHCP replies: {frames}"
        lengths[name] = frames[:2]
        _assert_no_secret(text, ESP_EMU_PSK)
    delta = len(long) - len(short)
    assert [b - a for a, b in zip(lengths[short], lengths[long])] == [delta, delta], lengths


# --- corrupted storage --------------------------------------------------------------------------------------

def test_scenario_access_point_on_corrupted_storage(image, chip, workdir):
    """Task 2.6 carry-over: on the corrupted image of test_boot_state.py the stored records are unreadable, so
    the unit is the D4 fail-safe: access point only, password `openevse`, and nothing is staged or written
    (the partition bytes are identical after the run)."""
    flash = _corrupted_image(image, workdir, "corrupted")
    before = flash.read_bytes()
    text = _run(chip, flash, workdir / "corrupted.log", DEFAULT_AP_PSK, timeout_s=40, exit_on=JOINED,
                save_state=True)
    assert "nvs: storage corrupted" in text
    assert "wifi: station network stored: false, AP password is the default: true" in text
    assert _ap_ms(text) <= 10_000
    assert JOINED in text, "the station could not join with the default password"
    assert not re.search(r"config: \w+(Stored|Erased)", text), "something was staged and stored"
    after = flash.read_bytes()
    assert _nvs_bytes(after) == _nvs_bytes(before), "the nvs partition changed"
    _assert_unchanged_outside(before, after, allowed=[])


# --- password stays private ---------------------------------------------------------------------------------

def test_scenario_password_stays_private(image, chip, workdir):
    """No password in the console log, whatever the path: a unit with a stored station network, an unknown
    one, and a custom AP password is booted, and every log of this module is searched for the bench passwords
    and for the default. The HTTP half of the scenario is `test_scenario_password_stays_private_over_http`."""
    nvs = nova_nvs_image(workdir, "private", ["--wifi-ssid", "no-such-net"],
                         secrets={"wifi_psk": OWNER_WIFI_PSK, "ap_psk": CUSTOM_AP_PSK})
    flash = copy_with_nvs(image, workdir, "private", nvs)
    text = _run(chip, flash, workdir / "private.log", None, timeout_s=25)
    assert "wifi: station connecting" in text, "the run must have exercised the station path"
    logs = [p.read_text(errors="replace") for p in workdir.glob("*.log")]
    assert len(logs) >= 1
    for log in logs:
        _assert_no_secret(log, CUSTOM_AP_PSK, OWNER_WIFI_PSK, ESP_EMU_PSK, DEFAULT_AP_PSK)


def _raw_exchange(port: int, method: str, path: str, host: str) -> tuple[int, bytes]:
    """(status, the whole answer: status line values, headers and body) of one request, retried for up to 20 s
    while the access point's two connection tasks are busy or closing (a SYN with no listener is reset)."""
    deadline = time.monotonic() + 20
    while True:
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        try:
            conn.putrequest(method, path, skip_host=True, skip_accept_encoding=True)
            conn.putheader("Host", host)
            conn.endheaders()
            response = conn.getresponse()
            body = response.read()
            headers = "".join(f"{k}: {v}\r\n" for k, v in response.getheaders())
            return response.status, f"{response.status} {response.reason}\r\n{headers}\r\n".encode() + body
        except (ConnectionError, http.client.HTTPException, socket.timeout):
            if time.monotonic() > deadline:
                raise
            time.sleep(0.5)
        finally:
            conn.close()


def test_scenario_password_stays_private_over_http(image, chip, workdir):
    """Spec `network` "Password stays private", HTTP half (carry-over of 4.1): on a unit whose access point is up
    with a custom password, and a stored home network with its passphrase, no route response (status line, headers
    and body, JSON and raw alike) and no `/debug/log` answer contains the access-point password, the home Wi-Fi
    passphrase or the default `openevse`; the console log of the same run neither. The routes: both documents, an
    unknown path, a refused Host, the stats, the log and 1024 raw TRNG bytes, all over the access point (the
    emulated station joins it with the password in force).
    The `/debug/log` answer is the console ring (m1-debug-console task 4.1: the first page of whole lines from the
    oldest held, about 1.9 KB), so ring lines are covered up to that page; the grep over every console message of
    a subscription is m1-debug-console task 5.4."""
    from test_http import AP_ADDRESS, Emu, wait_until

    nvs = nova_nvs_image(workdir, "private-http", ["--wifi-ssid", "no-such-net"],
                         secrets={"wifi_psk": OWNER_WIFI_PSK, "ap_psk": CUSTOM_AP_PSK})
    flash = copy_with_nvs(image, workdir, "private-http", nvs)
    emu = Emu(chip, flash, workdir / "private-http.log", ap_password=CUSTOM_AP_PSK, timeout_s=300)
    answers: dict[str, bytes] = {}
    try:
        # The unit tries the stored network for 60 s before the access point comes up (design D10).
        wait_until(lambda: _raw_exchange(emu.port, "GET", "/api/v1/info", AP_ADDRESS)[0] == 200,
                   timeout_s=240, what="HTTP over the access point")
        routes = [("GET", "/api/v1/info", AP_ADDRESS), ("GET", "/api/v1/state", AP_ADDRESS),
                  ("GET", "/api/v1/installer/system", AP_ADDRESS), ("GET", "/nope", AP_ADDRESS),
                  ("GET", "/api/v1/info", "evil.example"), ("GET", "/debug/stats", AP_ADDRESS),
                  ("GET", "/debug/log", AP_ADDRESS), ("GET", "/debug/rng?bytes=1024", AP_ADDRESS)]
        for method, path, host in routes:
            status, answer = _raw_exchange(emu.port, method, path, host)
            answers[f"{method} {path} Host: {host}"] = answer
            if path == "/debug/log":
                assert status == 200, f"/debug/log is not the console ring here: {status}"
        assert answers["GET /api/v1/info Host: 192.168.4.1"].startswith(b"200 ")
        assert answers["GET /debug/rng?bytes=1024 Host: 192.168.4.1"].startswith(b"200 ")
    finally:
        text = emu.stop()
    secrets = (CUSTOM_AP_PSK, OWNER_WIFI_PSK, DEFAULT_AP_PSK)
    for what, answer in answers.items():
        for secret in secrets:
            assert secret.encode() not in answer, f"a password is in the answer to {what}"
    assert re.search(r"access point '[^']+' up", text), "the access point was never up"
    _assert_no_secret(text, *secrets, ESP_EMU_PSK)


# --- mDNS (task 4.3) ----------------------------------------------------------------------------------------

MDNS_HOSTNAME = "nova-l2"
MDNS_GROUP = ("224.0.0.251", 5353)
TYPE_A, TYPE_PTR, TYPE_SRV = 1, 12, 33
# Any warning of the task: it cannot start, a send times out, or no hostname is stored.
MDNS_WARNING = re.compile(r"(WARN|ERROR)\s+\S*mdns:")


def _mdns_nvs(workdir: Path):
    return nova_nvs_image(workdir, "mdns", ["--fixture", "l2", "--hostname", MDNS_HOSTNAME])


def test_scenario_name_lookup_responder_starts_after_the_address(image, chip, workdir):
    """Spec "mDNS announces the hostname", start half: the responder starts for the address the station got
    and the stored hostname, and a unit with no station address (the access point only, or a station that
    cannot join) starts none. The announce line carries the address read from the stack, so it cannot come
    before the lease (esp-emu's DHCP answers within the same millisecond as the link, which is why the
    check is on the address and not on the order of the log lines). Which datagrams it answers is
    `test_scenario_name_lookup`; resolution on a real LAN is L3 (tasks 9.2, 9.5)."""
    flash = copy_with_nvs(image, workdir, "mdns-start", _mdns_nvs(workdir))
    text = _run(chip, flash, workdir / "mdns-start.log", None, timeout_s=40,
                until=(STATION_LEASE, "mdns: announcing"))
    address = re.search(r"net: station address (10\.0\.2\.\d+)", text)
    assert address, "no station address"
    announce = re.search(rf"mdns: announcing {MDNS_HOSTNAME}\.local at (\S+)", text)
    assert announce, "the responder never started"
    assert announce[1] == address[1], "announced address differs from the station's"
    assert _first_ms(text, "wifi: station connected") <= _first_ms(text, "mdns: announcing")
    assert not MDNS_WARNING.search(text), "the responder warned"

    # No station address: the provisioning access point only (no SSID), and a network that is not there.
    fresh = copy_with_nvs(image, workdir, "mdns-ap", b"\xFF" * nv.nvs_row()[1])
    text = _run(chip, fresh, workdir / "mdns-ap.log", None, timeout_s=15)
    assert AP_UP.search(text) and "mdns: announcing" not in text
    nvs = nova_nvs_image(workdir, "mdns-gone", ["--wifi-ssid", "no-such-net", "--hostname", MDNS_HOSTNAME])
    gone = copy_with_nvs(image, workdir, "mdns-gone", nvs)
    text = _run(chip, gone, workdir / "mdns-gone.log", None, timeout_s=20)
    assert "wifi: station connecting" in text and "mdns: announcing" not in text


def _dns_name(name: str) -> bytes:
    return b"".join(bytes([len(label)]) + label.encode() for label in name.split(".")) + b"\x00"


def _query(name: str, qtype: int) -> bytes:
    return struct.pack(">HHHHHH", 0, 0, 1, 0, 0, 0) + _dns_name(name) + struct.pack(">HH", qtype, 1)


def _read_name(data: bytes, at: int) -> tuple[str, int]:
    """(name, offset after it in the record) with compression pointers followed."""
    labels, end = [], None
    while True:
        n = data[at]
        if n == 0:
            return ".".join(labels), (end if end is not None else at + 1)
        if n & 0xC0 == 0xC0:
            end = end if end is not None else at + 2
            at = ((n & 0x3F) << 8) | data[at + 1]
        else:
            labels.append(data[at + 1:at + 1 + n].decode())
            at += 1 + n


def _records(data: bytes) -> list[tuple[str, int, bytes]]:
    """(owner, type, rdata) of every record of a DNS response; none for a query."""
    flags, qd, an, ns, ar = struct.unpack_from(">HHHHH", data, 2)
    if not flags & 0x8000:
        return []
    at = 12
    for _ in range(qd):
        _, at = _read_name(data, at)
        at += 4
    records = []
    for _ in range(an + ns + ar):
        owner, at = _read_name(data, at)
        rtype, _cls, _ttl, rdlen = struct.unpack_from(">HHIH", data, at)
        at += 10
        records.append((owner.lower(), rtype, data[at:at + rdlen]))
        at += rdlen
    return records


def _mdns_socket(port: int) -> socket.socket:
    """A socket that sends to the mDNS group. On port 5353 it is a member of the group and gets the multicast
    replies; on another port (0: any free one) it gets only what is sent to it."""
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    if port == MDNS_GROUP[1]:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEPORT, 1)
    sock.bind(("", port))
    if port == MDNS_GROUP[1]:
        sock.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP,
                        socket.inet_aton(MDNS_GROUP[0]) + socket.inet_aton("0.0.0.0"))
    sock.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_TTL, 1)
    sock.settimeout(0.25)
    return sock


def _received(sock: socket.socket, seconds: float) -> list[bytes]:
    """Every datagram that reaches `sock` in the next `seconds`."""
    deadline, datagrams = time.monotonic() + seconds, []
    while time.monotonic() < deadline:
        try:
            datagrams.append(sock.recvfrom(2048)[0])
        except socket.timeout:
            continue
    return datagrams


def _lookup_reply(sock: socket.socket, query: bytes, host: str, timeout_s: float = 5) -> bytes:
    """The first response on `sock` whose only record is the A record of `host`: the reply to a lookup, which an
    announcement (five records) is not. `query` is sent at once, then every second."""
    deadline, sent = time.monotonic() + timeout_s, 0.0
    while time.monotonic() < deadline:
        if time.monotonic() - sent >= 1:
            sock.sendto(query, MDNS_GROUP)
            sent = time.monotonic()
        try:
            data, _ = sock.recvfrom(2048)
            records = _records(data)
        except (socket.timeout, struct.error, IndexError, UnicodeDecodeError):
            continue
        if [(owner, rtype) for owner, rtype, _ in records] == [(host, TYPE_A)]:
            return data
    raise AssertionError(f"no reply to a lookup of {host} within {timeout_s} s")


def _mdns_exchange(queries: list[bytes], timeout_s: float, done) -> list[tuple[str, int, bytes]]:
    """Join the mDNS group on the host and send every query (from port 5353, so replies are multicast) every
    2 s from 3 s on (esp-emu's console is block-buffered into a file, so the log cannot say when the responder
    started), until `done(records)` or `timeout_s`. Returns every record received.
    esp-emu's mDNS relay (`user` network, docs/guides/NETWORKING.md) proxies the group between host and guest."""
    sock = _mdns_socket(MDNS_GROUP[1])
    start = time.monotonic()
    records, last_send, deadline = [], start + 1.0, start + timeout_s
    try:
        while time.monotonic() < deadline and not done(records):
            if time.monotonic() - last_send > 2:
                for q in queries:
                    sock.sendto(q, MDNS_GROUP)
                last_send = time.monotonic()
            try:
                data, _ = sock.recvfrom(2048)
            except socket.timeout:
                continue
            try:
                records += _records(data)
            except (struct.error, IndexError, UnicodeDecodeError):
                continue
    finally:
        sock.close()
    return records


def _simple_resolver_and_malformed_packets(host: str) -> None:
    """The second half of `test_scenario_name_lookup`, on the running unit."""
    lookup = _query(host, TYPE_A)
    legacy = b"\x12\x34" + lookup[2:]
    malformed = [
        legacy[:-2],  # the question for the host without its class
        legacy[:5] + b"\x02" + legacy[6:],  # after the host's question, a second one that is not there
        legacy[:12] + b"\xc0\x0c" + struct.pack(">HH", TYPE_A, 1),  # a name that points to itself
    ]
    group, other = _mdns_socket(MDNS_GROUP[1]), _mdns_socket(0)
    try:
        reply = _lookup_reply(other, legacy, host)
        assert reply[:2] == legacy[:2] and reply[4:6] == legacy[4:6], "identifier and question count"
        assert reply[12:len(legacy)] == legacy[12:], "the question is not repeated"
        _received(other, 1)  # replies to the retries of the lookup above
        for packet in malformed:
            other.sendto(packet, MDNS_GROUP)
        # Only a reply to these packets can reach this port.
        assert not _received(other, 2), "a malformed packet was answered"
        _lookup_reply(other, legacy, host)
        _lookup_reply(group, lookup, host)
    finally:
        group.close()
        other.close()


def test_scenario_name_lookup(image, chip, workdir):
    """Spec "mDNS announces the hostname", "Name lookup": a multicast query from the host for
    `<hostname>.local` (A) gets the station's address, and the `_http._tcp` browse query gets the PTR, the
    SRV on port 80 and the TXT. Then "Simple resolver" (a query from another port is answered to that port,
    with its identifier and question) and "Malformed packet" (no answer, and the next query is answered).
    "Asker gone" cannot be run here: esp-emu gives the guest a MAC for every sender it relays. The log is not
    checked for warnings: esp-emu is killed with its last lines still buffered. L2 evidence: the datagrams
    cross esp-emu's mDNS relay and its emulated Wi-Fi and the responder is the real firmware; a resolver on a
    real LAN is L3 (tasks 9.2, 9.5).
    Skipped (failed with NOVA_L2_STRICT=1) when the host cannot join the mDNS group."""
    flash = copy_with_nvs(image, workdir, "mdns", _mdns_nvs(workdir))
    log = workdir / "mdns.log"
    host = f"{MDNS_HOSTNAME}.local"

    def done(records):
        kinds = {(owner, rtype) for owner, rtype, _ in records}
        return {(host, TYPE_A), ("_http._tcp.local", TYPE_PTR)} <= kinds and any(t == TYPE_SRV for _, t in kinds)

    cmd = ["esp-emu", "--chip", chip, "--firmware", str(flash), "--net", "user,net=10.0.2.0/24", "--timeout", "60s"]
    with log.open("wb") as out:
        proc = subprocess.Popen(cmd, stdout=out, stderr=subprocess.STDOUT,
                                env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})
        try:
            records = _mdns_exchange(
                [_query(host, TYPE_A), _query("_http._tcp.local", TYPE_PTR)], timeout_s=50, done=done)
            _simple_resolver_and_malformed_packets(host)
        except OSError as e:
            proc.kill()
            _missing(f"the host cannot join the mDNS group: {e}")
        finally:
            proc.kill()
            proc.wait()
    a = [rdata for owner, rtype, rdata in records if owner == host and rtype == TYPE_A]
    assert a, f"no A record for {host}: {sorted({(o, t) for o, t, _ in records})}"
    assert all(re.fullmatch(r"10\.0\.2\.\d+", socket.inet_ntoa(rdata)) for rdata in a), \
        "A record is not an address of esp-emu's network (the station's lease)"
    assert any(rtype == TYPE_SRV and struct.unpack_from(">HHH", rdata)[2] == 80 for _, rtype, rdata in records), \
        "no SRV on port 80"
    assert any(owner == "_http._tcp.local" and rtype == TYPE_PTR for owner, rtype, _ in records), "no PTR"
    assert any(rtype == 16 for _, rtype, _ in records), "no TXT"
