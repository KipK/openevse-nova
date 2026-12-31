"""L2: factory reset and restart in firmware/esp32 (change m1-firmware-integration, task 5.7, design D5 "Factory
reset" and "Restart", D12 "Held tokens"; m1-api-v1 spec `local-api` "Factory reset during a charge"; spec
`firmware-runtime` "Button press during a reset", `http-server` "Zero-window reader of a reset answer"; the task
6.2 carry-over "a restart accepted mid-reset never cuts the erase").

Chain, one per test (a reset is destructive): the simulator (OpenEVSE_Emulator, its HTTP API mapped to drive the
vehicle) behind nova-rapi-relay `--augment` (the relay also injects the `$AN 0` presses), esp-emu with `hostfwd` to
the firmware's port 80, and an `nvs` image of a commissioned (16000 mA), claimed (the test PIN), mode Normal unit on
esp-emu's network. The API (before the reset), Nova's console and the relay's frame log are the oracles. After the
reset the unit has no network settings any more, so its station does not join esp-emu's network and the API is
out of reach: the restarted unit is checked on its console (the boot's configuration line: unclaimed, not
commissioned, installer maximum 0; the charger's `Limit` event: 0 mA, bound by the installer) and on the relay
(`$FS` again after the resync, no `$FE`).

What this proves is the emulated chain only. Not covered here: a press handled before the reset's Off is applied
(the latch and the Off are microseconds apart on core 1; the host cannot time a press between them: L1 in
`evse-core` task 3.2, L3 on the bench), a real zero-window reader (esp-emu's user network buffers a 150-byte answer
on the host side, so the 2 s write deadline of `http_socket.rs` cannot be provoked: L3; here the client stops
reading or resets its connection instead), the real controller and the classic ESP32 (L3). Switched on by
NOVA_L2_HTTP=1 and NOVA_L2_CONTROL=1 (ci-run.sh sets both for `nova` images), esp32s3 only. Logs in
`artifacts/reset/`.
"""
import contextlib
import http.client
import json
import os
import re
import shutil
import socket
import struct
import subprocess
import sys
import threading
import time
import urllib.request
import uuid
from pathlib import Path

import pytest

from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import AP_ADDRESS, STATION, _info_ok, http_request, wait_until
from test_smoke_chain import (AUGMENT, RELAY_DIR, SIM_IMAGE, _capture_stats, _control, _free_port, _relay_events,
                              _sim_answers, _spawn, _stop, _wait_relay_connected)

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

JSON = {"Content-Type": "application/json"}
RESET = "/api/v1/installer/factory-reset"
RESTART = "/api/v1/installer/restart"
CONFIRMED = json.dumps({"confirm": "factory-reset", "current_pin": TEST_PIN}).encode()
BANNER = "nova-esp32 "
# The charge starts after the resync and the 30 s minimum off time (charge-control D11, not shortened for tests).
CHARGE_WAIT_S = 180
REBOOT_WAIT_S = 120


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


def _sim(port: int, method: str, path: str) -> str:
    req = urllib.request.Request(f"http://127.0.0.1:{port}{path}", method=method, data=b"" if method == "POST" else None)
    with urllib.request.urlopen(req, timeout=10) as r:
        return r.read().decode()


@contextlib.contextmanager
def chain_unit(image: Path, workdir: Path, emu_timeout: str = "600s", nvs_args: tuple[str, ...] = (),
               limit_ma: int = 16_000, prepare=None, access_point: bool = False, phases: int = 1,
               secrets: dict[str, str] | None = None, relay_args: tuple[str, ...] = (),
               relay_setup: tuple[str, ...] = (), before_link=None):
    """A commissioned, claimed, mode Normal unit on the full chain with a vehicle plugged in and asking for charge,
    and one installer session (`auth`). Also used by test_supervision.py (task 6.1), test_isolation.py (task 7.3) and
    test_flash_churn.py (task 7.2); the last two lengthen `emu_timeout`: esp-emu exits when it runs out.
    `nvs_args` are extra `nova-nvs provision` arguments (task 7.2); `phases` is the installer record's phase count
    (m2-phases-energy-meter 6.1); `secrets` (`ap_psk`...) go into the `nvs` image through stdin (m2-phases-energy-meter 6.5: a provisioning
    record makes the map hold six keys); `limit_ma` is both the installer maximum and the
    user limit of the unit (task 8.4 starts at 32000 mA). `prepare` is called with the flash copy before the boot
    (test_image_validity.py seeds `otadata` with it, task 10.1). `access_point` boots the unit with no stored network
    instead (no network, so no hostname or SNTP setting either: `nova-nvs` needs an SSID for those): its access point runs, esp-emu's station joins it and the requests go through it (Host 192.168.4.1,
    `unit["host"]`; test_setup_restart.py, m1-setup-network 4.4). `relay_args` are extra relay options,
    `relay_setup` control lines sent to the relay before the unit starts (what its controller is), `before_link` is
    called with (port, host, relay control port) once HTTP answers and before the RAPI link is waited for."""
    # The chip first: on esp32 the chain cannot run at all, and the forced-single image is built for esp32s3 only,
    # so a strict esp32 run must skip here rather than fail on that missing image.
    chip = os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    if not image.is_file():
        _missing(f"firmware image not found: {image}")
    for tool in ("esp-emu", "docker", "cargo"):
        if shutil.which(tool) is None:
            _missing(f"{tool} not on PATH")
    if not AUGMENT:
        _missing("the button presses and the heartbeat need the relay's --augment (NOVA_L2_AUGMENT=1)")
    shutil.rmtree(workdir, ignore_errors=True)
    workdir.mkdir(parents=True)
    nvs = nova_nvs_image(workdir, "commissioned", [*([] if access_point else
                                                      ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", ""]),
                                                   "--installer-max-ma", str(limit_ma), "--user-limit-ma", str(limit_ma),
                                                   "--phases", str(phases),
                                                   *nvs_args], secrets=secrets)
    host = AP_ADDRESS if access_point else STATION
    flash = copy_with_nvs(image, workdir, "commissioned", nvs)
    if prepare is not None:
        prepare(flash)

    sim_port, sim_http, uart_port, relay_ctl, emu_ctl, http_port = (_free_port() for _ in range(6))
    name = f"nova-l2-sim-{uuid.uuid4().hex[:8]}"
    procs: list[subprocess.Popen] = []
    emu_log, relay_log = workdir / "emu.log", workdir / "relay.log"
    try:
        subprocess.run(["docker", "run", "-d", "--rm", "--name", name, "-p", f"127.0.0.1:{sim_port}:8023",
                        "-p", f"127.0.0.1:{sim_http}:8080", "-e", "SERIAL_MODE=tcp", SIM_IMAGE],
                       check=True, capture_output=True, timeout=120)
        deadline = time.monotonic() + 30
        while not _sim_answers(sim_port):
            assert time.monotonic() < deadline, "simulator did not answer $GV within 30 s"
            time.sleep(0.5)
        emu_cmd = ["esp-emu", "--chip", chip, "--firmware", str(flash), "--uart1-tcp", f"127.0.0.1:{uart_port}",
                   "--timeout", emu_timeout, "--net", f"user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:{http_port}-:80",
                   "--control-tcp", f"127.0.0.1:{emu_ctl}", "--log-file", str(workdir / "emu-host.log"),
                   *(["--wifi-fw-ap-password", "openevse"] if access_point else [])]
        emu = _spawn(emu_cmd, emu_log, env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})
        procs.append(emu)
        assert _control(emu_ctl, "en low") == "ok", "esp-emu refused `en low`"
        procs.append(_spawn([sys.executable, "-m", "nova_rapi_relay", "--strict", "--augment", *relay_args,
                             "--esp", f"127.0.0.1:{uart_port}", "--evse", f"127.0.0.1:{sim_port}",
                             "--control", f"127.0.0.1:{relay_ctl}", "--log", str(relay_log)],
                            workdir / "relay.out", cwd=RELAY_DIR))
        _wait_relay_connected(relay_ctl, 60)
        for line in relay_setup:
            assert _control(relay_ctl, line) == "ok", f"the relay refused `{line}`"
        assert _control(emu_ctl, "en high") == "ok", "esp-emu refused `en high`"
        wait_until(lambda: _info_ok(http_port, host), timeout_s=120, what=f"HTTP on {host}")
        if before_link is not None:
            before_link(http_port, host, relay_ctl)
        wait_until(lambda: "Link(Up)" in emu_log.read_text(errors="replace"), timeout_s=60, what="the RAPI link up")
        wait_until(lambda: wait_sim_api(sim_http), timeout_s=30, what="the simulator's HTTP API")
        for path in ("/api/evse/enable", "/api/ev/connect", "/api/ev/request_charge"):
            _sim(sim_http, "POST", path)
        yield {"port": http_port, "emu_log": emu_log, "relay_log": relay_log, "relay_ctl": relay_ctl,
               "emu": emu, "emu_ctl": emu_ctl, "sim_http": sim_http, "workdir": workdir, "host": host,
               # For a test that replaces the emulator process (test_manual_start.py): its command, and `procs`,
               # whose first entry is the process to stop.
               "emu_cmd": emu_cmd, "procs": procs,
               "auth": _login(http_port, host)}
    finally:
        if procs:  # the figures of the unit as the test left it, for the CI artifacts (8.6)
            _capture_stats(http_port, workdir / "debug-stats.txt", procs[0])
        for p in reversed(procs):
            _stop(p)
        subprocess.run(["docker", "rm", "-f", name], capture_output=True, timeout=60)


@pytest.fixture
def unit(request):
    """`chain_unit` on the `test` image, one per test (a reset is destructive)."""
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "reset" / \
        request.node.name.removeprefix("test_scenario_")
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), workdir) as unit:
        yield unit


def wait_sim_api(port: int) -> bool:
    return bool(_sim(port, "GET", "/api/evse/status"))


def _log(unit) -> str:
    return unit["emu_log"].read_text(errors="replace")


def _state(port: int) -> dict:
    status, _, doc = http_request(port, "GET", "/api/v1/state")
    assert status == 200, (status, doc)
    return doc


def _login(port: int, host: str = STATION) -> dict:
    status, _, doc = http_request(port, "POST", "/api/v1/auth/login", host=host, headers=JSON,
                                  body=json.dumps({"pin": TEST_PIN}).encode(), timeout=30)
    assert status == 200, (status, doc)
    return {"Authorization": f"Bearer {doc['token']}"}


def _wait_reboot(unit, banners: int) -> None:
    wait_until(lambda: _log(unit).count(BANNER) > banners, timeout_s=REBOOT_WAIT_S, what="the unit to restart")


def _offset_of(text: str, needle: str, start: int = 0) -> int:
    i = text.find(needle, start)
    assert i >= 0, f"`{needle}` not in the console after offset {start}"
    return i


FRESH = "config: commissioned=false installer_max_ma=0 pin=Unclaimed mode=Normal"


def _assert_fresh(unit, relay_from: int) -> None:
    """The restarted unit (console after the last banner) loaded no record: unclaimed, not commissioned, the gate
    closed (installer maximum 0, nothing permitted), its link up again; the relay then sees `$FS` and no `$FE`."""
    def restarted() -> str | None:
        text = _log(unit)
        after = text[text.rfind(BANNER):]
        return after if "Link(Up)" in after else None

    after = wait_until(restarted, timeout_s=60, what="the link up after the restart", step_s=0.5)
    assert FRESH in after, after[:2000]
    assert re.search(r"Limit \{ permitted_ma: 0, binding: Installer \}", after), "the gate is not closed"
    time.sleep(3)  # a few link periods after the resync
    cmds = _relay_cmds_from(unit, relay_from)
    after_gv = cmds[len(cmds) - cmds[::-1].index("GV"):] if "GV" in cmds else []
    print(f"Nova's commands after the restart's resync: {after_gv}")
    assert "FS" in after_gv, after_gv
    assert "FE" not in cmds, f"a `$FE` from the reset to the end: {cmds}"


def _relay_cmds_from(unit, start_bytes: int) -> list[str]:
    text = unit["relay_log"].read_text(errors="replace")[start_bytes:]
    return [b for k, _, b in _relay_events(text) if k == "cmd"]


def test_scenario_factory_reset_during_a_charge_with_a_button_press(unit):
    """A confirmed reset with the right PIN while charging, with `$AN 0` injected by the relay as soon as the
    console shows the latch and again after the 202 (during the erase): `$FS` is sent, the 202 comes once the
    controller sleeps, the erase runs and completes, no `$FE` is sent from the reset to the restart, no press
    resumes, and Nova comes back unclaimed with the gate closed. The press lands after the reset's Off was applied
    (L2 cannot time it between the latch and the Off; that window is L1 and L3)."""
    port = unit["port"]
    wait_until(lambda: _state(port)["status"]["kind"] == "charging", timeout_s=CHARGE_WAIT_S,
               what="the charge to start", step_s=2)
    auth = unit["auth"]
    banners = _log(unit).count(BANNER)
    console_from = len(_log(unit))
    relay_from = len(unit["relay_log"].read_text(errors="replace"))
    answer = {}

    def post():
        answer["reply"] = http_request(port, "POST", RESET, headers={**JSON, **auth}, body=CONFIRMED, timeout=40)

    poster = threading.Thread(target=post)
    poster.start()
    wait_until(lambda: "reset: latch taken" in _log(unit)[console_from:], timeout_s=30, what="the latch",
               step_s=0.02)
    assert _control(unit["relay_ctl"], "inject esp $AN 0") == "ok"
    latch_seen = time.monotonic()
    poster.join(timeout=40)
    status, _, doc = answer["reply"]
    assert (status, doc) == (202, {}), (status, doc)
    print(f"press injected {time.monotonic() - latch_seen:.3f} s before the 202 arrived")
    try:
        assert _control(unit["relay_ctl"], "inject esp $AN 0") == "ok"
    except OSError:
        pass  # the unit may already be restarting; the first press is the one the scenario needs
    _wait_reboot(unit, banners)

    console = _log(unit)[console_from:]
    latch = _offset_of(console, "reset: latch taken")
    proven = _offset_of(console, "reset: pause proven", latch)
    ordered = _offset_of(console, "reset: answer written or abandoned, erase ordered", proven)
    complete = _offset_of(console, "config: factory reset complete", ordered)
    reboot = _offset_of(console, BANNER, complete)
    presses = re.findall(r"Button \{ long_press: false, action: (\w+)", console[latch:reboot])
    print(f"button actions between the latch and the restart: {presses}")
    assert presses, "the injected press never reached the charger"
    # Both presses land after the reset's Off was applied: mode Off is authoritative.
    assert all(p == "IgnoredModeOff" for p in presses), presses

    cmds = _relay_cmds_from(unit, relay_from)
    # Nova's commands up to its restart: the restarted unit starts its resync with `$GV`.
    before_restart = cmds[:cmds.index("GV")] if "GV" in cmds else cmds
    print(f"Nova's commands from the reset to the restart: {before_restart}")
    assert "FS" in before_restart, before_restart
    assert "FE" not in before_restart, before_restart
    _assert_fresh(unit, relay_from)


def test_scenario_restart_accepted_mid_reset_is_held(unit):
    """Task 6.2 carry-over (safety review of 2.4): a restart accepted right after the reset's 202, while the erase is
    ordered but not done (the `config-delay` hook holds each of the config task's observations 1000 ms), is held
    until the reset completes: the restart lands only after `factory reset complete` and the unit is fresh."""
    port = unit["port"]
    auth = unit["auth"]
    relay_from = len(unit["relay_log"].read_text(errors="replace"))
    banners = _log(unit).count(BANNER)
    console_from = len(_log(unit))
    status, _, doc = http_request(port, "POST", "/debug/config-delay", headers=JSON, body=b'{"ms": 1000}')
    assert status == 200, (status, doc)
    status, _, doc = http_request(port, "POST", RESET, headers={**JSON, **auth}, body=CONFIRMED, timeout=40)
    assert (status, doc) == (202, {}), (status, doc)
    status, _, doc = http_request(port, "POST", RESTART, headers={**JSON, **auth}, body=b"{}", timeout=10)
    assert (status, doc) == (202, {}), (status, doc)
    _wait_reboot(unit, banners)
    console = _log(unit)[console_from:]
    ordered = _offset_of(console, "reset: answer written or abandoned, erase ordered")
    requested = _offset_of(console, "restart: answer written or abandoned, restart requested", ordered)
    held = console.find("restart: held while the factory reset runs", requested)
    complete = _offset_of(console, "config: factory reset complete", ordered)
    reboot = _offset_of(console, BANNER, ordered)
    assert complete < reboot, "the restart cut the erase"
    if held < 0:
        pytest.fail("the restart was not held: the erase completed before it was looked at, nothing tested")
    assert held < complete, "held only after the reset completed"
    _assert_fresh(unit, relay_from)


def _raw_reset(port: int, auth: dict) -> socket.socket:
    """The reset request on a raw socket that is never read."""
    s = socket.create_connection(("127.0.0.1", port), timeout=10)
    head = (f"POST {RESET} HTTP/1.1\r\nHost: {STATION}\r\nContent-Type: application/json\r\n"
            f"Authorization: {auth['Authorization']}\r\nContent-Length: {len(CONFIRMED)}\r\n\r\n").encode()
    s.sendall(head + CONFIRMED)
    return s


def test_scenario_reset_client_never_reads_the_202(unit):
    """Spec `http-server` "Zero-window reader of a reset answer", as far as L2 goes: the client sends the reset and
    never reads (its socket stays open). The 202 is written into the network buffers, the token is dropped, the
    erase runs and Nova restarts fresh."""
    auth = unit["auth"]
    relay_from = len(unit["relay_log"].read_text(errors="replace"))
    banners = _log(unit).count(BANNER)
    console_from = len(_log(unit))
    s = _raw_reset(unit["port"], auth)
    try:
        _wait_reboot(unit, banners)
    finally:
        s.close()
    console = _log(unit)[console_from:]
    ordered = _offset_of(console, "reset: answer written or abandoned, erase ordered")
    _offset_of(console, "config: factory reset complete", ordered)
    _assert_fresh(unit, relay_from)


def test_scenario_reset_client_resets_before_the_202(unit):
    """The client sends the reset and resets its connection (RST) once the latch is taken, before the 202: the
    handler still runs to its verdict (picoserve 0.21 does not drop a running handler, `auth.rs` module doc), the
    token is dropped once `write_to` returns, and the erase still runs and Nova restarts fresh. The write does not
    report an error here: embassy-net 0.9 ends a flush without error once the socket is closed (`tcp.rs` `flush`),
    so this proves the client-gone path, not the failed-write log line of `http.rs` (that one needs a write that
    hits the 2 s deadline: L3). (Were a
    later picoserve to drop the handler, the flow would end with nothing erased and the latch released, also safe,
    and this test would say so.)"""
    auth = unit["auth"]
    relay_from = len(unit["relay_log"].read_text(errors="replace"))
    banners = _log(unit).count(BANNER)
    console_from = len(_log(unit))
    s = _raw_reset(unit["port"], auth)
    try:
        wait_until(lambda: "reset: latch taken" in _log(unit)[console_from:], timeout_s=30, what="the latch",
                   step_s=0.02)
    finally:
        s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
        s.close()
    _wait_reboot(unit, banners)
    console = _log(unit)[console_from:]
    proven = _offset_of(console, "reset: pause proven")
    ordered = _offset_of(console, "reset: answer written or abandoned, erase ordered", proven)
    _offset_of(console, "config: factory reset complete", ordered)
    _assert_fresh(unit, relay_from)


# --- restart scenarios (task 6.2, design D5 "Restart", spec `firmware-runtime` "Restart does not lose a stored Off") --

MODE = "/api/v1/commands/mode"
_SETTLED = re.compile(r"(\d+) +INFO +\S+: restart: configuration settled after (\d+) ms "
                      r"\(waited for observation (\w+), store (\w+), user write (\w+), publish (\w+)\), restarting")


def _post(unit, path: str, body: bytes, *, auth: bool = False, expect: int = 200):
    headers = {**JSON, **unit["auth"]} if auth else JSON
    status, _, doc = http_request(unit["port"], "POST", path, headers=headers, body=body, timeout=40)
    assert status == expect, (path, status, doc)
    return doc


def _settled(console: str) -> dict:
    """The restart's last `settled` line: when, after how long, and what it waited for (a change during the log flush
    sends the restart back to waiting, and the next line counts it). A restart that gave up at its 10 s bound logs
    `not settled` instead, which fails here."""
    assert "restart: configuration not settled" not in console, "the restart gave up at its bound"
    m = next(reversed(list(_SETTLED.finditer(console))), None)
    assert m, "no `restart: configuration settled` line before the restart"
    waited = {"at_ms": int(m.group(1)), "after_ms": int(m.group(2)), "observation": m.group(3) == "true",
              "store": m.group(4) == "true", "user_write": m.group(5) == "true", "publish": m.group(6) == "true"}
    print(f"restart: {waited}")
    return waited


def _restart_and_wait(unit) -> str:
    """Restart through the installer route; the console from the request to the restarted unit's link up."""
    banners = _log(unit).count(BANNER)
    console_from = len(_log(unit))
    assert _post(unit, RESTART, b"{}", auth=True, expect=202) == {}
    _wait_reboot(unit, banners)
    wait_until(lambda: "Link(Up)" in _log(unit)[console_from:].rsplit(BANNER, 1)[-1], timeout_s=60,
               what="the link up after the restart", step_s=0.5)
    return _log(unit)[console_from:]


def _assert_restarted_off(unit, console: str) -> None:
    """The restarted unit booted mode Off from a whole user record (loaded, nothing unreadable), commissioned as
    before, and serves mode Off."""
    boot = console[console.rfind(BANNER):]
    assert re.search(r"config: commissioned=true installer_max_ma=16000 pin=\w+ mode=Off storage=writable", boot), \
        boot[:2000]
    assert "config: User Loaded" in boot, boot[:2000]
    assert "Unreadable" not in boot, boot[:2000]
    state = wait_until(lambda: _state(unit["port"]), timeout_s=60, what="the state after the restart")
    assert state["mode"] == "off", state


def _off(unit) -> None:
    _post(unit, MODE, b'{"mode": "off"}')


def _warm(port: int) -> http.client.HTTPConnection:
    """A kept-alive connection that already served one request, so the next one goes out at once."""
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=40)
    conn.request("GET", "/api/v1/info", headers={"Host": STATION})
    reply = conn.getresponse()
    reply.read()
    assert reply.status == 200, reply.status
    return conn


RACE_ATTEMPTS = 4  # the race is timing: under esp-emu 10 ms is not always shorter than a flash store


def _off_then_restart_at_once(unit) -> str:
    """One attempt: Off and the installer restart back to back on warm connections; the console from the Off to the
    restarted unit's link up."""
    port = unit["port"]
    off_conn, restart_conn = _warm(port), _warm(port)
    banners = _log(unit).count(BANNER)
    console_from = len(_log(unit))
    try:
        off_conn.request("POST", MODE, body=b'{"mode": "off"}', headers={"Host": STATION, **JSON})
        off = off_conn.getresponse()
        off.read()
        restart_conn.request("POST", RESTART, body=b"{}", headers={"Host": STATION, **JSON, **unit["auth"]})
        restart = restart_conn.getresponse()
        restart.read()
    finally:
        off_conn.close()
        restart_conn.close()
    assert (off.status, restart.status) == (200, 202), (off.status, restart.status)
    _wait_reboot(unit, banners)
    wait_until(lambda: "Link(Up)" in _log(unit)[console_from:].rsplit(BANNER, 1)[-1], timeout_s=60,
               what="the link up after the restart", step_s=0.5)
    return _log(unit)[console_from:]


def _back_to_normal(unit) -> None:
    """Between attempts: a new session (the restart dropped the old one) and mode Normal, stored, so the next Off is a
    change that has to be stored again."""
    unit["auth"] = _login(unit["port"])
    console_from = len(_log(unit))
    _post(unit, MODE, b'{"mode": "normal"}')
    wait_until(lambda: "config: UserStored" in _log(unit)[console_from:], timeout_s=30,
               what="mode Normal stored", step_s=0.1)
    assert _state(unit["port"])["mode"] == "normal"


def test_scenario_restart_right_after_mode_off(unit):
    """Mode Off, then an installer restart sent the moment the Off is answered (well within the scenario's 100 ms),
    each on a connection already open, flash writes succeeding: the Off is still being stored or due when the
    restart is requested (its `settled` line says so), `config: UserStored` comes after the request and before the
    restart, and the unit restarts in mode Off.

    Whether the 10 ms gap beats the store is timing, and under esp-emu it sometimes does not (the Off is already
    stored when the restart arrives). The scenario is repeated, mode Normal restored between attempts, up to
    RACE_ATTEMPTS times until one attempt is the race; the safety assertions (the Off stored before the restart, the
    unit restarts in mode Off) hold on every attempt. No attempt hitting the race fails the test: it proved nothing."""
    for attempt in range(1, RACE_ATTEMPTS + 1):
        console = _off_then_restart_at_once(unit)
        waited = _settled(console)
        reboot = console.find(BANNER)
        raced = waited["store"] or waited["user_write"]
        if raced:
            requested = _offset_of(console, "restart: answer written or abandoned, restart requested")
            stored = _offset_of(console, "config: UserStored", requested)
            assert stored < console.find(BANNER, requested), "the restart came before the Off was stored"
        else:  # the store won the race: it must still have happened before the restart
            assert 0 <= console.find("config: UserStored") < reboot, "the restart came before the Off was stored"
        _assert_restarted_off(unit, console)
        print(f"restart right after mode Off: attempt {attempt} of {RACE_ATTEMPTS}, race {'hit' if raced else 'missed'}")
        if raced:
            return
        if attempt < RACE_ATTEMPTS:
            _back_to_normal(unit)
    pytest.fail(f"the Off was already stored when the restart was requested on all {RACE_ATTEMPTS} attempts: no race")


@pytest.mark.parametrize("delay_ms", [500, 4000])
def test_scenario_restart_with_a_slow_configuration_task(unit, delay_ms):
    """The `config-delay` hook holds each of the `config` task's observations 500 ms, then 4000 ms, more than the 2000 ms
    that a restart waited before `m4-restart-waits`; mode Off, then an installer
    restart as soon as the Off is answered: the restart waits for the late observation (its `settled` line says so)
    and the store, and the unit restarts in mode Off."""
    _post(unit, "/debug/config-delay", f'{{"ms": {delay_ms}}}'.encode())
    _off(unit)
    console = _restart_and_wait(unit)
    waited = _settled(console)
    assert waited["observation"], "the delayed observation was not in the restart's way: nothing tested"
    _assert_restarted_off(unit, console)


def test_scenario_installer_restart_during_a_settings_write(unit):
    """The `flash-churn` hook erases a scratch sector every 20 ms through the one flash owner; mode Off, then an
    installer restart as soon as the Off is answered, while the user record is due or being written: the restart
    lands only once the write completed (the `settled` line says what was in its way) and the record reads back
    whole after the restart, mode Off."""
    _post(unit, "/debug/flash-churn", b'{"period_ms": 20}')
    time.sleep(0.5)
    _off(unit)
    console = _restart_and_wait(unit)
    waited = _settled(console)
    assert waited["store"] or waited["user_write"], "no settings write in the restart's way: nothing tested"
    assert _offset_of(console, "config: UserStored") < console.find(BANNER), "the restart came before the store"
    assert "hooks: flash churn" in _log(unit), "the flash churn did not run"
    _assert_restarted_off(unit, console)


def test_scenario_restart_right_after_a_new_current_limit(unit):
    """A new permanent limit, then an installer restart as soon as it is answered: the limit does not wait for its 30 s,
    it is stored between the request and the restart, and the unit comes back with it (`m4-restart-saves-settings`)."""
    assert _state(unit["port"])["limits"]["permanent_ma"] != 10_000, "nothing to change"
    _post(unit, "/api/v1/commands/permanent-limit", b'{"limit_ma": 10000}')
    console = _restart_and_wait(unit)
    waited = _settled(console)
    assert waited["user_write"], "the new limit was not in the restart's way: nothing tested"
    requested = _offset_of(console, "restart: answer written or abandoned, restart requested")
    stored = _offset_of(console, "config: UserStored", requested)
    assert stored < console.find(BANNER, requested), "the restart came before the limit was stored"
    state = wait_until(lambda: _state(unit["port"]), timeout_s=60, what="the state after the restart")
    assert state["limits"]["permanent_ma"] == 10_000, state


def test_scenario_restart_after_a_completed_factory_reset(unit):
    """A factory reset completes its erase with flash writes succeeding: the restart it requests lands as soon as
    the `config` task saw the state as of the request, well under the 10 s bound (guest time from the reset's
    completion to the restart's `settled` line)."""
    relay_from = len(unit["relay_log"].read_text(errors="replace"))
    banners = _log(unit).count(BANNER)
    console_from = len(_log(unit))
    _post(unit, RESET, CONFIRMED, auth=True, expect=202)
    _wait_reboot(unit, banners)
    console = _log(unit)[console_from:]
    complete = re.search(r"(\d+) +INFO +\S+: config: factory reset complete, restart requested", console)
    assert complete, console[-3000:]
    waited = _settled(console)
    elapsed = waited["at_ms"] - int(complete.group(1))
    print(f"factory reset complete to restart settled: {elapsed} ms of guest time, wait {waited['after_ms']} ms")
    assert 0 <= elapsed < 1000 and waited["after_ms"] < 1000, (elapsed, waited)
    _assert_fresh(unit, relay_from)


def test_restart_hold_by_a_wedged_reset_is_capped_at_60_s(unit):
    """Safety review of 6.1/6.2: a `config` task wedged in an `.await` (the `config-delay` hook at 120 s, so it never
    takes the erase order in time) holds a restart accepted after the reset's 202. The watchdog does not end that
    (both cores run), so the restart stops waiting 60 s (guest time) after the hold began, says so, and restarts
    within the 10 s bound after that, the erase not done: nothing was erased, the unit comes back commissioned
    (every prefix of the erase is safe, m1-config D8)."""
    banners = _log(unit).count(BANNER)
    console_from = len(_log(unit))
    _post(unit, "/debug/config-delay", b'{"ms": 120000}')
    time.sleep(1)  # the config task takes its next snapshot (every 500 ms) and starts the 120 s wait
    _post(unit, RESET, CONFIRMED, auth=True, expect=202)
    _post(unit, RESTART, b"{}", auth=True, expect=202)
    wait_until(lambda: _log(unit).count(BANNER) > banners, timeout_s=300, what="the capped restart", step_s=1)
    wait_until(lambda: "config: commissioned=" in _log(unit)[console_from:].rsplit(BANNER, 1)[-1], timeout_s=60,
               what="the configuration line of the restarted unit", step_s=0.5)
    console = _log(unit)[console_from:]
    held = re.search(r"(\d+) +INFO +\S+: restart: held while the factory reset runs", console)
    cut = re.search(r"(\d+) +WARN +\S+: restart: held 60000 ms by the factory reset, restarting without waiting", console)
    assert held and cut, console[-3000:]
    reboot = console.find(BANNER, cut.end())
    assert reboot > 0 and "config: factory reset complete" not in console[:reboot], "the erase ran after all"
    print(f"hold from {held.group(1)} ms to {cut.group(1)} ms of guest time")
    assert 60_000 <= int(cut.group(1)) - int(held.group(1)) <= 60_100, (held.group(1), cut.group(1))
    # The largest time: the first line of the new boot, with its small time, comes before its banner.
    last = max(int(ms) for ms in re.findall(r"^ *(\d+) +[A-Z]+ +\S+: ", console[cut.start():reboot], re.M))
    assert 0 < last - int(cut.group(1)) <= 10_100, f"restart {last - int(cut.group(1))} ms after the cap"
    after = console[reboot:]
    assert re.search(r"config: commissioned=true installer_max_ma=16000", after), after[:2000]
