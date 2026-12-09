"""L2 smoke: esp-emu UART1 <-> nova-rapi-relay (--strict) <-> OpenEVSE_Emulator ($GV/$GS round trip).

Starts a simulator container, the relay and esp-emu with the firmware image given in
NOVA_L2_IMAGE, waits for the firmware's `rapi: <ms> RX $OK ...` capture lines and checks that the
$GV and $GS replies were received and decoded. Everything is torn down at the end, also on failure.
See README.md for the environment variables. L2 evidence only: nothing here is hardware-verified.
"""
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

REPO = Path(__file__).resolve().parents[2]
RELAY_DIR = REPO / "tools" / "nova-rapi-relay"
DEFAULT_IMAGE = REPO / "spikes/fw-std/dist/fw-std-esp32s3-tls.merged.bin"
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
RELAY_DELAY_S = float(os.environ.get("NOVA_L2_RELAY_DELAY_S", "0"))

# Firmware log lines: the raw `rapi: <ms> TX|RX <escaped>` line is identical in both spikes; the decoded-reply
# lines differ (defaults are fw-std's). Override per image through the environment.
# The `emu` image of firmware/esp32 prints `~` for every `$` (design D13); ci-run.sh sets
# NOVA_L2_NO_DOLLAR for it, and only then is `~` accepted in place of `$`.
_SIGIL = r"~" if os.environ.get("NOVA_L2_NO_DOLLAR") else r"\$"
RX_OK = re.compile(rf"rapi: \d+ RX {_SIGIL}OK (?P<data>[^\\]*?) :(?P<seq>[0-9A-F]{{2}})\^[0-9A-F]{{2}}\\r")
GV_DATA = re.compile(os.environ.get("NOVA_L2_GV_DATA", r"^\d+\.\d+\.\d+ \d+\.\d+\.\d+$"))
GS_DATA = re.compile(os.environ.get("NOVA_L2_GS_DATA", r"^[0-9A-Fa-f]{2} \d+ [0-9A-Fa-f]{2} [0-9A-Fa-f]{4}$"))
GV_DECODED = re.compile(os.environ.get("NOVA_L2_GV_DECODED", r"rapi: version Ok\("))
GS_DECODED = re.compile(os.environ.get("NOVA_L2_GS_DECODED", r"rapi: status Ok\("))


def _free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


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
    for stale in ("relay.log", "emu.log", "heap.txt"):  # the relay appends: start each run clean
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
    sim_port, uart_port, relay_ctl, emu_ctl = _free_port(), _free_port(), _free_port(), _free_port()
    name = f"nova-l2-sim-{uuid.uuid4().hex[:8]}"
    procs: list[subprocess.Popen] = []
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
                                 "--esp", f"127.0.0.1:{uart_port}", "--evse", f"127.0.0.1:{sim_port}",
                                 "--control", f"127.0.0.1:{relay_ctl}", "--log", str(artifacts / "relay.log")],
                                artifacts / "relay.out", cwd=RELAY_DIR))

        cmd = ["esp-emu", "--chip", chip, "--firmware", str(image),
               "--uart1-tcp", f"127.0.0.1:{uart_port}", "--timeout", f"{int(WAIT_S) + 30 + int(RELAY_DELAY_S)}s",
               "--net", "user,net=10.0.2.0/24", "--log-file", str(artifacts / "emu-host.log")]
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
        yield {"emu_log": emu_log, "relay_log": artifacts / "relay.log", "emu": emu, "chip": chip}
    finally:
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
