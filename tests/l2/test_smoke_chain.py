"""L2 smoke: esp-emu UART1 <-> nova-rapi-relay (--strict) <-> OpenEVSE_Emulator ($GV/$GS round trip).

Starts a simulator container, the relay and esp-emu with the firmware image given in
NOVA_L2_IMAGE, waits for the firmware's `rapi: <ms> RX $OK ...` capture lines and checks that the
$GV and $GS replies were received and decoded. On firmware/esp32 images (`NOVA_L2_CONTROL=1`, relay with
`--augment`) it also checks the control core against the relay's frame log: the scenario 1 resync order, the
target re-sent before `$GV` after an injected `$AB`, and `$SB` only after a current-generation run target.
Everything is torn down at the end, also on failure.
See README.md for the environment variables. L2 evidence only: nothing here is hardware-verified.
"""
import http.client
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import time
import uuid
from pathlib import Path

import pytest

from ports import free_port as _free_port

REPO = Path(__file__).resolve().parents[2]
RELAY_DIR = REPO / "tools" / "nova-rapi-relay"
DEFAULT_IMAGE = REPO / "firmware/esp32/dist/nova-test-esp32s3.merged.bin"
SIM_IMAGE = os.environ.get("NOVA_L2_SIM_IMAGE", "ghcr.io/jeremypoulter/openevse_emulator:latest")
WAIT_S = float(os.environ.get("NOVA_L2_WAIT", "90"))
# CI sets this so a missing image or tool fails the run instead of silently skipping it.
STRICT = os.environ.get("NOVA_L2_STRICT") == "1"
# The firmware's first RAPI frame must not be sent before the relay is connected to esp-emu's UART1 TCP
# bridge: esp-emu discards UART1 TX while no client is attached, and on the classic chip the lost reply
# never timed out (timer wake-ups are not delivered there; CI run 48231011018). So the chip is held
# in reset (`en low` on --control-tcp) until the relay reports both sides up. NOVA_L2_HOLD_FOR_RELAY=0
# switches that off; NOVA_L2_RELAY_DELAY_S delays the relay start (test knob to reproduce the race).
HOLD_FOR_RELAY = os.environ.get("NOVA_L2_HOLD_FOR_RELAY", "1") == "1"
# `--augment`: the relay emulates the controller's heartbeat, `$SV`, `$SB` boot lock and `$FF` (relay README).
AUGMENT = os.environ.get("NOVA_L2_AUGMENT") == "1"
RELAY_DELAY_S = float(os.environ.get("NOVA_L2_RELAY_DELAY_S", "0"))

# Firmware log lines: the raw `rapi: <ms> TX|RX <escaped>` line is the same in every image; the decoded-reply
# lines differ (defaults are Nova's, as in ci-run.sh). Override per image through the environment.
# The `emu` image of firmware/esp32 prints `~` for every `$` (design D13); ci-run.sh sets
# NOVA_L2_NO_DOLLAR for it, and only then is `~` accepted in place of `$`.
_SIGIL = r"~" if os.environ.get("NOVA_L2_NO_DOLLAR") else r"\$"
RX_OK = re.compile(rf"rapi: \d+ RX {_SIGIL}OK (?P<data>[^\\]*?) :(?P<seq>[0-9A-F]{{2}})\^[0-9A-F]{{2}}\\r")
GV_DATA = re.compile(os.environ.get("NOVA_L2_GV_DATA", r"^\d+\.\d+\.\d+ \d+\.\d+\.\d+$"))
GS_DATA = re.compile(os.environ.get("NOVA_L2_GS_DATA", r"^[0-9A-Fa-f]{2} \d+ [0-9A-Fa-f]{2} [0-9A-Fa-f]{4}$"))
GV_DECODED = re.compile(os.environ.get("NOVA_L2_GV_DECODED", r"charger: event [0-9]+ Link\(Up\)"))
GS_DECODED = re.compile(os.environ.get("NOVA_L2_GS_DECODED", r"charger: event [0-9]+ Status\((?!Unknown)"))


def _skip_or_fail(reason: str) -> None:
    if STRICT:
        pytest.fail(reason)
    pytest.skip(reason)


def _chip_for(image: Path) -> str:
    chip = os.environ.get("NOVA_L2_CHIP")
    if chip:
        return chip
    return "esp32s3" if "esp32s3" in image.name else "esp32"


def _spawn(cmd, log: Path, cwd=None, env=None) -> subprocess.Popen:
    out = log.open("wb")
    return subprocess.Popen(cmd, cwd=cwd, env=env, stdout=out, stderr=subprocess.STDOUT,
                            start_new_session=True)


def _capture_stats(port: int, path: Path, emu: subprocess.Popen | None) -> None:
    """Best-effort `GET /debug/stats` of a test image into `path`, taken just before the unit is stopped, so the CI
    artifacts carry the device-side figures (control stack high-water, free heap, worst gaps) of every run
    (m1-firmware-integration 8.6). Never fails a test: an image without the route or a unit that no longer
    answers leaves the reason in the file."""
    if emu is None or emu.poll() is not None:
        path.write_text("unit not running\n")
        return
    try:
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
        conn.putrequest("GET", "/debug/stats", skip_host=True, skip_accept_encoding=True)
        conn.putheader("Host", "10.0.2.2")  # the station address: the Host check rejects anything else
        conn.endheaders()
        r = conn.getresponse()
        path.write_text(f"HTTP {r.status}\n{r.read().decode(errors='replace')}\n")
        conn.close()
    except (OSError, http.client.HTTPException) as e:
        path.write_text(f"no answer: {e!r}\n")


def _stop(proc: subprocess.Popen) -> None:
    if proc.poll() is None:
        os.killpg(proc.pid, signal.SIGTERM)
        try:
            proc.wait(5)
        except subprocess.TimeoutExpired:
            os.killpg(proc.pid, signal.SIGKILL)
            proc.wait(5)


def _control(port: int, line: str, timeout: float = 10) -> str:
    """One newline-delimited command on a control port (esp-emu --control-tcp, relay --control)."""
    deadline = time.monotonic() + timeout
    while True:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=2) as s:
                s.sendall(line.encode() + b"\n")
                return s.makefile("r").readline().strip()
        except OSError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.1)


def _wait_relay_connected(relay_ctl: int, timeout: float) -> None:
    deadline = time.monotonic() + timeout
    status = ""
    while time.monotonic() < deadline:
        try:
            status = _control(relay_ctl, "status", 2)
        except OSError:
            status = "no control port"
        if "esp=up" in status and "evse=up" in status:
            return
        time.sleep(0.1)
    raise AssertionError(f"relay not connected to esp-emu and the simulator within {timeout:.0f} s: {status}")


def _sim_answers(port: int) -> bool:
    """The container port is mapped before the simulator listens: probe with a real command."""
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1) as s:
            s.settimeout(1)
            s.sendall(b"$GV^35\r")
            return b"$OK" in s.recv(256)
    except OSError:
        return False


@pytest.fixture(scope="module")
def artifacts() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts"))
    base.mkdir(parents=True, exist_ok=True)
    for stale in ("relay.log", "emu.log", "heap.txt", "debug-stats.txt"):  # the relay appends: start each run clean
        (base / stale).unlink(missing_ok=True)
    return base


@pytest.fixture(scope="module")
def chain(artifacts):
    image = Path(os.environ.get("NOVA_L2_IMAGE", DEFAULT_IMAGE))
    if not image.is_file():
        _skip_or_fail(f"firmware image not found: {image} (build it, or set NOVA_L2_IMAGE)")
    for tool in ("esp-emu", "docker"):
        if not shutil.which(tool):
            _skip_or_fail(f"{tool} not on PATH")
    chip = _chip_for(image)
    if os.environ.get("NOVA_L2_STA_JOIN"):
        # The station network comes from a `system` record (task 4.1), not from the build: merge the L2
        # fixture (esp-emu's public myssid / mypassword) into a copy of the image.
        if not shutil.which("cargo"):
            _skip_or_fail("cargo not on PATH (needed to run tools/nova-nvs for the station fixture)")
        from nvs_support import copy_with_nvs, nova_nvs_image
        fixture = nova_nvs_image(artifacts, "l2-station", ["--fixture", "l2"], pin=False)
        image = copy_with_nvs(image, artifacts, "l2-station", fixture)
    sim_port, uart_port, relay_ctl, emu_ctl, http_port = (_free_port() for _ in range(5))
    name = f"nova-l2-sim-{uuid.uuid4().hex[:8]}"
    procs: list[subprocess.Popen] = []
    emu = None
    try:
        subprocess.run(
            ["docker", "run", "-d", "--rm", "--name", name, "-p", f"127.0.0.1:{sim_port}:8023",
             "-e", "SERIAL_MODE=tcp", SIM_IMAGE],
            check=True, capture_output=True, timeout=120)
        deadline = time.monotonic() + 30
        while not _sim_answers(sim_port):
            assert time.monotonic() < deadline, "simulator did not answer $GV within 30 s"
            time.sleep(0.5)

        def start_relay() -> None:
            procs.append(_spawn([sys.executable, "-m", "nova_rapi_relay", "--strict",
                                 *(["--augment"] if AUGMENT else []),
                                 "--esp", f"127.0.0.1:{uart_port}", "--evse", f"127.0.0.1:{sim_port}",
                                 "--control", f"127.0.0.1:{relay_ctl}", "--log", str(artifacts / "relay.log")],
                                artifacts / "relay.out", cwd=RELAY_DIR))

        cmd = ["esp-emu", "--chip", chip, "--firmware", str(image),
               "--uart1-tcp", f"127.0.0.1:{uart_port}", "--timeout", f"{int(WAIT_S) + 30 + int(RELAY_DELAY_S)}s",
               # hostfwd: the host reaches the firmware's HTTP port through its station (10.0.2.2), for
               # `/debug/stats` of test images (task 5.2).
               "--net", f"user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:{http_port}-:80",
               "--log-file", str(artifacts / "emu-host.log")]
        if HOLD_FOR_RELAY:
            cmd += ["--control-tcp", f"127.0.0.1:{emu_ctl}"]
        elf = os.environ.get("NOVA_L2_ELF")
        if elf:
            cmd += ["--elf", elf]
        emu_log = artifacts / "emu.log"
        if HOLD_FOR_RELAY or RELAY_DELAY_S:
            # Emulator first: the chip is held in reset as early as the control port answers.
            emu = _spawn(cmd, emu_log, env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})
            procs.append(emu)
            if HOLD_FOR_RELAY:
                assert _control(emu_ctl, "en low") == "ok", "esp-emu refused `en low`"
            time.sleep(RELAY_DELAY_S)
            start_relay()
            if HOLD_FOR_RELAY:
                _wait_relay_connected(relay_ctl, 60)
                assert _control(emu_ctl, "en high") == "ok", "esp-emu refused `en high`"
        else:
            start_relay()
            emu = _spawn(cmd, emu_log, env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})
            procs.append(emu)
        yield {"emu_log": emu_log, "relay_log": artifacts / "relay.log", "emu": emu, "chip": chip,
               "relay_ctl": relay_ctl, "http_port": http_port}
    finally:
        if os.environ.get("NOVA_L2_STA_JOIN"):  # without the station there is no HTTP to ask
            _capture_stats(http_port, artifacts / "debug-stats.txt", emu)
        for p in reversed(procs):
            _stop(p)
        subprocess.run(["docker", "rm", "-f", name], capture_output=True, timeout=60)


def _read(path: Path) -> str:
    return path.read_text(errors="replace") if path.exists() else ""


def _wait_for(chain, done) -> str:
    deadline = time.monotonic() + WAIT_S
    text = ""
    while time.monotonic() < deadline:
        text = _read(chain["emu_log"])
        if done(text):
            return text
        if chain["emu"].poll() is not None:
            text = _read(chain["emu_log"])
            break
        time.sleep(0.5)
    return text


@pytest.mark.skipif(not os.environ.get("NOVA_L2_STA_JOIN"), reason="NOVA_L2_STA_JOIN not set")
def test_scenario_station_joins_the_emulated_access_point(chain):
    """The radio runs and the station gets a DHCP lease from esp-emu's access point (nova images)."""
    pattern = re.compile(os.environ["NOVA_L2_STA_JOIN"])
    log = _wait_for(chain, lambda t: pattern.search(t))
    assert pattern.search(log), "station did not join; wifi/net lines: " + "\n".join(
        line for line in log.splitlines() if "wifi:" in line or "net:" in line)


@pytest.mark.skipif(not os.environ.get("NOVA_L2_NO_DOLLAR"), reason="NOVA_L2_NO_DOLLAR not set")
def test_scenario_emulator_console_carries_a_rapi_frame(chain):
    """Emulator image (firmware/esp32): the console logs the raw frames with `~`, never a `$`."""
    tx = re.compile(r"rapi: \d+ TX ~G[VS] :[0-9A-F]{2}\^[0-9A-F]{2}")
    log = _wait_for(chain, lambda t: tx.search(t))
    assert tx.search(log), "no raw RAPI TX frame in the console"
    firmware_lines = [line for line in log.splitlines() if re.match(r"\s*\d+ (INFO|WARN|ERROR) ", line)]
    assert firmware_lines, "no firmware line in the console"
    assert not [line for line in firmware_lines if "$" in line]


def test_scenario_rapi_gv_gs_roundtrip_through_relay(chain):
    def done(t):
        return GV_DECODED.search(t) and GS_DECODED.search(t)

    log = _wait_for(chain, done)
    replies = [m.group("data") for m in RX_OK.finditer(log)]
    heap = [line for line in log.splitlines() if "heap[" in line]
    (chain["emu_log"].parent / "heap.txt").write_text("\n".join(heap) + "\n")

    assert any(GV_DATA.match(d) for d in replies), f"no $GV reply seen; RX replies: {replies}"
    assert any(GS_DATA.match(d) for d in replies), f"no $GS reply seen; RX replies: {replies}"
    assert GV_DECODED.search(log), "firmware did not log a decoded $GV reply"
    assert GS_DECODED.search(log), "firmware did not log a decoded $GS reply"

    # Same exchange seen from the relay side (strict mode: seq id echoed back, CR-only framing).
    relay = _read(chain["relay_log"])
    assert re.search(r"ESP→EVSE forwarded \$GV\^", relay), relay
    assert re.search(r"EVSE→ESP forwarded \$OK \d+\.\d+\.\d+ \d+\.\d+\.\d+ :[0-9A-F]{2}\^", relay), relay
    assert re.search(r"ESP→EVSE forwarded \$GS\^", relay), relay
    assert re.search(r"EVSE→ESP forwarded \$OK [0-9A-Fa-f]{2} .* :[0-9A-F]{2}\^", relay), relay
    assert "dropped" not in relay


# ---- Control core (m1-firmware-integration task 3.1, design D4/D15), from the relay's frame log ----
# These run on nova images (`NOVA_L2_CONTROL=1`, set by ci-run.sh) after the smoke above, in file order:
# the reboot check changes the controller state, so it comes after the cold-boot check, and the boot-lock
# check reads the whole log last. A fresh unit (no `nvs` records until task 2.4) has no installer maximum,
# so its target is a pause (`$FS`) and it never sends `$SB`: the boot-lock check asserts that (no `$FE`
# anywhere means no `$SB`) and checks the release rule for every `$SB` once records load (task 2.4).
CONTROL = os.environ.get("NOVA_L2_CONTROL") == "1"
control_only = pytest.mark.skipif(not CONTROL, reason="NOVA_L2_CONTROL not set")

# `<ms> ESP→EVSE forwarded|answered $BODY[ :SS]^CK\r`: the commands Nova sent, in wire order (`answered`
# = handled by the relay's --augment emulation). Relay-originated `injected` commands are not Nova's.
_ESP_CMD = re.compile(r"^\s*(\d+) ESP→EVSE (?:forwarded|answered) \$([^\\^]*?)(?: :[0-9A-F]{2})?\^[0-9A-F]{2}\\r$")
_AB = re.compile(r"^\s*(\d+) EVSE→ESP injected \$AB ")
_LINK_UP = re.compile(r"charger: event \d+ Link\(Up\)")
# Nova's own console: `rapi: <ms> TX|RX <raw>`, `$` shown as `~` on the images whose console filters it.
_EMU_TX = re.compile(r"rapi: \d+ TX [$~]([^\\^]*?)(?: :[0-9A-F]{2})?\^")
_EMU_RX_AB = re.compile(r"rapi: \d+ RX [$~]AB ")


def _relay_events(text: str) -> list[tuple[str, int, str]]:
    """('cmd', ms, body without `$`) for each command Nova sent, ('ab', ms, '') for each injected `$AB`."""
    out = []
    for line in text.splitlines():
        if m := _ESP_CMD.match(line):
            out.append(("cmd", int(m.group(1)), m.group(2)))
        elif m := _AB.match(line):
            out.append(("ab", int(m.group(1)), ""))
    return out


def _is_target_frame(body: str) -> bool:
    """A frame the link sends to bring the controller to its target: `$FS`, `$FE` or `$SC n V`. This
    includes the comms-loss cap `$SC 6 V` that follows a pause after a controller reboot (link D8), which is
    not a run target: use `_run_state` for pause or run."""
    return body in ("FS", "FE") or bool(re.fullmatch(r"SC \d+ V", body))


def _run_state(bodies: list[str]) -> str | None:
    """The last `FS` (pause) or `FE` (run) among `bodies`, or None."""
    return next((b for b in reversed(bodies) if b in ("FS", "FE")), None)


def _last_tx_before_ab(emu_text: str) -> str | None:
    """From Nova's console: the body of the last frame it wrote before it logged the last `$AB` it read.
    `uart_rx` logs a line right after handing it to the control task, with no await in between, so a frame
    logged before that line was chosen before the control turn could see the `$AB`."""
    last_tx, at_ab = None, None
    for line in emu_text.splitlines():
        if m := _EMU_TX.search(line):
            last_tx = m.group(1)
        elif _EMU_RX_AB.search(line):
            at_ab = last_tx
    return at_ab


def _wait_relay(chain, done, what: str) -> list[tuple[str, int, str]]:
    deadline = time.monotonic() + WAIT_S
    while time.monotonic() < deadline:
        events = _relay_events(_read(chain["relay_log"]))
        if done(events):
            return events
        assert chain["emu"].poll() is None, f"esp-emu exited while waiting for {what}"
        time.sleep(0.5)
    raise AssertionError(f"timed out waiting for {what}; Nova's commands: "
                         f"{[b for k, _, b in _relay_events(_read(chain['relay_log'])) if k == 'cmd'][:60]}")


def _first_resync(events) -> list[str]:
    """Nova's commands from its first `$GV` to the first `$GS` (scenario 1 resync), retries collapsed."""
    bodies = [b for kind, _, b in events if kind == "cmd"]
    start = bodies.index("GV")
    end = bodies.index("GS", start)
    seq = bodies[start:end + 1]
    return [b for i, b in enumerate(seq) if i == 0 or b != seq[i - 1]]


@control_only
def test_scenario_cold_boot_resync_order(chain):
    """Scenario 1: `$GV $GY ($SY) $SV $GE $GC $GS`, the link up, then the target first."""
    def done(events):
        bodies = [b for kind, _, b in events if kind == "cmd"]
        return "GS" in bodies and any(_is_target_frame(b) for b in bodies[bodies.index("GS"):])

    events = _wait_relay(chain, done, "the first resync and a target")
    resync = _first_resync(events)
    names = [b.split(" ")[0] for b in resync]
    expected = ["GV", "GY", "SY", "SV", "GE", "GC", "GS"] if "SY" in names else ["GV", "GY", "SV", "GE", "GC", "GS"]
    assert names == expected, f"resync order {resync}"
    if "SY" in names:
        # Configure (interval 1-60 s, comms-loss current 6 A), never a bare pulse or the installer-only 165.
        assert re.fullmatch(r"SY ([1-9]|[1-5]\d|60) 6", resync[names.index("SY")]), resync
    bodies = [b for kind, _, b in events if kind == "cmd"]
    after = bodies[bodies.index("GS") + 1]
    assert _is_target_frame(after), f"first command after the resync is {after!r}, not the target; {bodies[:20]}"
    log = _wait_for(chain, lambda t: _LINK_UP.search(t))
    assert _LINK_UP.search(log), "the charger never reported the link up"


@control_only
def test_scenario_core1_progress_and_stack_after_the_resync(chain):
    """Task 3.3 (design D14), after scenario 1: the 10 s control-stack lines carry the core-1 progress counter, which
    rises from line to line, and the high-water is at most 50 % of the window (dual layout: core 1). esp32s3 only:
    the periodic lines come from the heap task, which the classic-chip `emu` image never reaches (esp-emu 1.5.0 does
    not return from `WifiController::new`, the same wait as the other network tests)."""
    if chain["chip"] != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, the periodic log task never runs")
    from test_hooks import assert_core1_headroom_and_progress, core1_samples
    text = _wait_for(chain, lambda t: len(core1_samples(t)) >= 3)
    assert_core1_headroom_and_progress(text, "dual")
    print(f"control stack and progress counter: {core1_samples(text)}")


@control_only
def test_scenario_controller_reboot_target_resent_before_gv(chain):
    """Injected `$AB` (relay `reboot` under --augment): the target in force is re-sent, then the resync's `$GV`."""
    _wait_for(chain, lambda t: _LINK_UP.search(t))
    synced = _wait_relay(chain, lambda ev: any(k == "cmd" and _is_target_frame(b) for k, _, b in ev), "a target")
    before = sum(1 for k, _, _ in synced if k == "ab")
    reply = _control(chain["relay_ctl"], "reboot" if AUGMENT else "inject esp $AB 00 8.2.3")
    assert reply == "ok", reply

    def resynced(events):
        abs_ = [i for i, (k, _, _) in enumerate(events) if k == "ab"]
        return len(abs_) > before and any(
            k == "cmd" and b == "GS" and any(bb == "GV" for kk, _, bb in events[abs_[before]:i] if kk == "cmd")
            for i, (k, _, b) in enumerate(events) if i > abs_[before])

    events = _wait_relay(chain, resynced, "the resync after the injected $AB")
    ab_index = [i for i, (k, _, _) in enumerate(events) if k == "ab"][before]
    before_ab = [b for k, _, b in events[:ab_index] if k == "cmd"]
    in_force = _run_state(before_ab)
    after = [(ms, b) for k, ms, b in events[ab_index + 1:] if k == "cmd"]
    gv = next(i for i, (_, b) in enumerate(after) if b == "GV")
    resent = [b for _, b in after[:gv]]
    # One command may have been on the wire already when the `$AB` arrived: a poll that Nova wrote before it
    # read the `$AB` (its console order; no host-time bound, so this holds on the emu image too, D15).
    if resent and not _is_target_frame(resent[0]):
        assert _last_tx_before_ab(_read(chain["emu_log"])) == resent[0], f"after the $AB: {after[:gv + 1]}"
        resent = resent[1:]
    # The target in force first; a pause is followed by the comms-loss cap `$SC 6 V` (a pause carries no
    # current and the reboot restored the EEPROM maximum; link design D8, charge-control safety review 6.6).
    # A run target (re-sent as its last target frame) is not exercised until records load (task 2.4).
    expected = ["FS", "SC 6 V"] if in_force == "FS" else \
        [[b for b in before_ab if _is_target_frame(b)][-1]]
    assert resent == expected, f"target in force {in_force!r}; between the $AB and $GV: {after[:gv + 1]}"
    names = [b.split(" ")[0] for _, b in after[gv:]]
    assert names[:names.index("GS") + 1] in (["GV", "GY", "SV", "GE", "GC", "GS"],
                                             ["GV", "GY", "SY", "SV", "GE", "GC", "GS"]), after
    if AUGMENT:  # the emulated controller keeps the heartbeat in EEPROM: no `$SY <i> <a>` again
        assert "SY" not in names[:names.index("GS")], after


@control_only
@pytest.mark.skipif(not os.environ.get("NOVA_L2_STA_JOIN"), reason="NOVA_L2_STA_JOIN not set (no HTTP without the station)")
def test_scenario_rapi_figures_over_a_live_chain(chain):
    """Task 5.2 (the worst RAPI gap and round trip, deferred from 3.1): on a `test-hooks` image with a controller
    (the simulator through the relay) `/debug/stats` reports the figures the control turn measures: a round trip
    (frame written to reply read, as the control turn sees it) above 0 and under the 2000 ms reply timeout, and a
    gap between two frames written at least as long. L2: the emulated UART and a simulated controller; the real
    figures with Wi-Fi activity on a 4 MB board are L3 (task 1.8)."""
    from test_http import http_request, wait_until

    def figures():
        status, _, doc = http_request(chain["http_port"], "GET", "/debug/stats", host="10.0.2.2", timeout=10)
        return doc if status == 200 and doc["rapi"]["round_trip_worst_ms"] > 0 else None

    doc = wait_until(figures, timeout_s=WAIT_S, what="a RAPI round trip in /debug/stats", step_s=1.0)
    rapi = doc["rapi"]
    assert 0 < rapi["round_trip_worst_ms"] < 2000, doc
    assert rapi["gap_worst_ms"] >= 1, doc
    assert doc["control"]["turns"] > 0 and doc["control"]["stuck_turns"] == 0, doc
    print(f"rapi figures over the live chain: {rapi}")


@pytest.mark.skipif(not os.environ.get("NOVA_L2_STA_JOIN"), reason="NOVA_L2_STA_JOIN not set")
def test_scenario_login_keeps_the_rapi_link_on_time(chain):
    """Task 5.6 (m1-api-v1 "Login during a charge", design D5): the PBKDF2 steps of a first claim and of five
    logins (5000 iterations each, in steps of 1000 with a yield) run on core 0 outside every lock, so the control
    turn keeps writing its frames: the worst gap between two RAPI frames written over that window stays under
    2000 ms (the link writes at least once a second), and no turn was stuck. The unit of this chain is unclaimed
    (`pin=False`). L2: emulated cores and UART, a simulated controller in state A (no vehicle, so no charge: the
    charging part of the scenario is L3); one 1000-iteration step is about 50 ms in esp-emu (m1-api-v1 D11)."""
    from test_http import http_request, wait_until

    port, host = chain["http_port"], "10.0.2.2"
    json_ct = {"Content-Type": "application/json"}
    wait_until(lambda: http_request(port, "GET", "/debug/stats", host=host, timeout=10)[2]["rapi"]["round_trip_worst_ms"] > 0,
               timeout_s=WAIT_S, what="a RAPI round trip in /debug/stats", step_s=1.0)
    assert http_request(port, "POST", "/debug/stats-reset", host=host, headers=json_ct)[0] == 200
    status, _, doc = http_request(port, "POST", "/api/v1/auth/pin", host=host, headers=json_ct,
                                  body=b'{"new_pin":"482916"}', timeout=30)
    assert (status, doc) == (200, {}), (status, doc)
    for _ in range(5):
        status, _, doc = http_request(port, "POST", "/api/v1/auth/login", host=host, headers=json_ct,
                                      body=b'{"pin":"482916"}', timeout=30)
        assert status == 200 and len(doc["token"]) == 32, (status, doc)
    status, _, doc = http_request(port, "GET", "/debug/stats", host=host, timeout=10)
    assert status == 200, (status, doc)
    assert 0 < doc["rapi"]["gap_worst_ms"] < 2000, doc
    assert doc["control"]["stuck_turns"] == 0, doc
    print(f"rapi figures over a claim and 5 logins: {doc['rapi']}, control {doc['control']}")


@control_only
def test_scenario_boot_lock_released_only_after_a_current_generation_target(chain):
    """Every `$SB` follows, in its own generation (from the `$GV` that started it), the resync's `$GS` and, as the last
    target frame before it but `$FS`, a current applied with `$SC n V`; after a `$FS`, a status read too (the sleep). A unit that never ran (no `$FE`
    in the whole log: a fresh unit) sends no `$SB` at all; the comms-loss `$SC 6 V` after a pause does not
    count as a run target."""
    def generations(events) -> list[list[str]]:
        """Nova's commands split at each `$GV` (a resync, or a probe while down)."""
        out: list[list[str]] = []
        for kind, _, body in events:
            if kind == "cmd":
                if body == "GV" or not out:
                    out.append([])
                out[-1].append(body)
        return out

    def synced_with_target(events) -> int:
        return sum(any(_is_target_frame(b) for b in g[g.index("GS") + 1:]) for g in generations(events) if "GS" in g)

    # At least the boot generation reaches a target (and the reboot check's generation, when it ran before).
    events = _wait_relay(chain, lambda ev: synced_with_target(ev) >= 1, "a target in a synced generation")
    bodies = [b for k, _, b in events if k == "cmd"]
    sb_count = bodies.count("SB")
    if "FE" not in bodies:
        assert sb_count == 0, f"$SB from a unit that never ran: {bodies}"
    for generation in generations(events):
        for i, body in enumerate(generation):
            if body != "SB":
                continue
            before_sb = generation[:i]
            assert "GS" in before_sb, f"$SB before the resync completed: {generation}"
            since_sync = before_sb[before_sb.index("GS") + 1:]
            if _run_state(since_sync) == "FS":
                asleep = since_sync[len(since_sync) - since_sync[::-1].index("FS"):]
                assert "GS" in asleep, f"$SB after `$FS` without a status read: {generation}"
            targets = [b for b in since_sync if _is_target_frame(b) and b != "FS"]
            assert targets and re.fullmatch(r"SC \d+ V", targets[-1]), \
                f"$SB without a current applied in this generation: {generation}"
    print(f"boot-lock check: {sb_count} $SB over {synced_with_target(events)} synced generations with a target")
    log = _read(chain["emu_log"])
    # No received byte was lost between the UART reader and the control turn during the whole run (a loss
    # logs "dropping to the next line end"), and the link consumed every deadline it asked for.
    assert "dropping to the next line end" not in log
    assert "not consumed by the tick" not in log
