"""L2: the debug console of firmware/esp32 (change m1-debug-console, task 4.2; the full scenarios of group 5 come
later and extend this file).

Chain: the simulator (OpenEVSE_Emulator) behind nova-rapi-relay `--augment`, esp-emu with the firmware's station on
esp-emu's network and `hostfwd` to its port 80, and an `nvs` image of a claimed, not commissioned unit (the test PIN
of nvs_support). Oracles: the console messages of `/api/v1/events`, `GET /debug/log` (test images), Nova's console
output and the relay's frame log.

- Reading (design D2, D3): a client without a token opens the event stream, sends `{"console":{}}` and receives a
  `console` message whose text holds `rapi:` lines that `/debug/log` holds too, with the same boot identifier; a
  resubscription with the message's cursor reads on (`restarted` false).
- Commands (design D4, D5, D7): with an installer session, `PUT installer/console` on, `$GE` answered `ok` with its
  reply; a forbidden command refused 422 with no frame at the relay and only its command code in the log; the
  option off refuses 409 `console_disabled`.

What this proves is the emulated chain only (esp-emu, a simulated controller); the classic ESP32 and the real
controller are L3 (task 6.3). Switched on by NOVA_L2_HTTP=1 and NOVA_L2_CONTROL=1, esp32s3 only. Logs in
`artifacts/console/`.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import time
import uuid
from pathlib import Path

import pytest

from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import STATION, _info_ok, http_request, wait_until
from test_smoke_chain import (AUGMENT, RELAY_DIR, SIM_IMAGE, _control, _free_port, _relay_events, _sim_answers, _spawn,
                              _stop, _wait_relay_connected)
from ws_client import Closed, WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

JSON = {"Content-Type": "application/json"}
TOGGLE = "/api/v1/installer/console"
COMMAND = "/api/v1/installer/console/rapi"
# A `rapi:` frame line of the ring: `<ms> INFO  rapi: <ms> TX|RX <escaped>`.
_RAPI_LINE = re.compile(r"^ *\d+ INFO +rapi: \d+ (?:TX|RX) ")


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


def _chain(name: str, claimed: bool):
    """A not commissioned unit on the full chain, answering HTTP, with the RAPI link up; `claimed` adds the test PIN
    and one installer session (its `Authorization` header in `auth`), otherwise the unit has no credentials record
    (`test_console_secrets.py`). As `test_installer.py`'s fixture, in its own artifacts directory `name`."""
    image = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not image.is_file():
        _missing(f"firmware image not found: {image} (set NOVA_L2_IMAGE)")
    for tool in ("esp-emu", "docker", "cargo"):
        if shutil.which(tool) is None:
            _missing(f"{tool} not on PATH")
    chip = os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / name
    shutil.rmtree(workdir, ignore_errors=True)
    workdir.mkdir(parents=True)
    nvs = nova_nvs_image(workdir, "claimed" if claimed else "unclaimed",
                         ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", ""], pin=claimed)
    flash = copy_with_nvs(image, workdir, "claimed", nvs)

    sim_port, uart_port, relay_ctl, emu_ctl, http_port = (_free_port() for _ in range(5))
    container = f"nova-l2-sim-{uuid.uuid4().hex[:8]}"
    procs: list[subprocess.Popen] = []
    emu_log, relay_log = workdir / "emu.log", workdir / "relay.log"
    try:
        subprocess.run(["docker", "run", "-d", "--rm", "--name", container, "-p", f"127.0.0.1:{sim_port}:8023",
                        "-e", "SERIAL_MODE=tcp", SIM_IMAGE], check=True, capture_output=True, timeout=120)
        deadline = time.monotonic() + 30
        while not _sim_answers(sim_port):
            assert time.monotonic() < deadline, "simulator did not answer $GV within 30 s"
            time.sleep(0.5)
        emu = _spawn(["esp-emu", "--chip", chip, "--firmware", str(flash), "--uart1-tcp", f"127.0.0.1:{uart_port}",
                      "--timeout", "900s", "--net", f"user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:{http_port}-:80",
                      "--control-tcp", f"127.0.0.1:{emu_ctl}", "--log-file", str(workdir / "emu-host.log")],
                     emu_log, env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})
        procs.append(emu)
        assert _control(emu_ctl, "en low") == "ok", "esp-emu refused `en low`"
        procs.append(_spawn([sys.executable, "-m", "nova_rapi_relay", "--strict", *(["--augment"] if AUGMENT else []),
                             "--esp", f"127.0.0.1:{uart_port}", "--evse", f"127.0.0.1:{sim_port}",
                             "--control", f"127.0.0.1:{relay_ctl}", "--log", str(relay_log)],
                            workdir / "relay.out", cwd=RELAY_DIR))
        _wait_relay_connected(relay_ctl, 60)
        assert _control(emu_ctl, "en high") == "ok", "esp-emu refused `en high`"
        wait_until(lambda: _info_ok(http_port, STATION), timeout_s=120, what="HTTP on the station address")
        wait_until(lambda: "Link(Up)" in emu_log.read_text(errors="replace"), timeout_s=60, what="the RAPI link up")
        unit = {"port": http_port, "emu_log": emu_log, "relay_log": relay_log, "workdir": workdir, "auth": {}}
        if claimed:
            status, _, doc = http_request(http_port, "POST", "/api/v1/auth/login", headers=JSON,
                                          body=json.dumps({"pin": TEST_PIN}).encode())
            assert status == 200, (status, doc)
            unit["auth"] = {"Authorization": f"Bearer {doc['token']}"}
        yield unit
    finally:
        for p in reversed(procs):
            _stop(p)
        subprocess.run(["docker", "rm", "-f", container], capture_output=True, timeout=60)


@pytest.fixture(scope="module")
def unit():
    """A claimed unit with one installer session."""
    yield from _chain("console", True)


def _log(unit) -> str:
    return unit["emu_log"].read_text(errors="replace")


def _connect(port: int) -> WsClient:
    """The event stream without any `Authorization` (reading is user level, design D4), retried while hostfwd finds
    no listening task."""
    deadline = time.monotonic() + 10
    while True:
        try:
            return WsClient.connect(port, host=STATION)
        except (ConnectionError, Closed):
            if time.monotonic() > deadline:
                raise
            time.sleep(0.5)


def _next_console(ws: WsClient, timeout_s: float = 5.0) -> dict:
    """The next `console` message; states, `info` and events on the way are skipped."""
    deadline = time.monotonic() + timeout_s
    while True:
        message = ws.recv_json(timeout=max(0.1, deadline - time.monotonic()))
        if message.get("type") == "console":
            return message


def _debug_log(port: int) -> tuple[dict, set[str]]:
    """Every page of `/debug/log` from the oldest line held: the first page's document and all the lines."""
    status, _, doc = http_request(port, "GET", "/debug/log")
    assert status == 200, (status, doc)
    first, lines, page = doc, set(doc["text"].splitlines()), doc
    for _ in range(20):  # the ring is 4 KiB, about two pages; new lines keep coming
        if not page["text"]:
            break
        status, _, page = http_request(port, "GET", f"/debug/log?after={page['next']}")
        assert status == 200, (status, page)
        lines |= set(page["text"].splitlines())
    return first, lines


def _command(unit, text: str) -> tuple[int, dict]:
    status, _, doc = http_request(unit["port"], "POST", COMMAND, headers={**JSON, **unit["auth"]},
                                  body=json.dumps({"command": text}).encode(), timeout=20)
    return status, doc


def _toggle(unit, on: bool) -> None:
    status, _, doc = http_request(unit["port"], "PUT", TOGGLE, headers={**JSON, **unit["auth"]},
                                  body=json.dumps({"rapi_console": on}).encode())
    assert (status, doc) == (200, {"rapi_console": on}), (status, doc)


def test_scenario_read_without_a_token(unit):
    """A subscriber without a token gets a `console` message of whole lines with `rapi:` frame lines, the same lines
    `/debug/log` holds and the same boot identifier (the second half of the task 4.1 check); a resubscription with the
    message's cursor reads on in the same boot, and no line holds the installer PIN."""
    ws = _connect(unit["port"])
    try:
        ws.send(0x1, b'{"console":{}}')
        first = _next_console(ws)
        assert set(first) == {"type", "boot", "next", "dropped", "restarted", "rapi_console", "text"}, first
        assert re.fullmatch(r"[0-9a-f]{8}", first["boot"]) and first["restarted"] is True, first
        assert first["rapi_console"] is False and first["text"].endswith("\n"), first
        lines = first["text"].splitlines()
        rapi_lines = [line for line in lines if _RAPI_LINE.match(line)]
        assert rapi_lines, lines
        doc, ring = _debug_log(unit["port"])
        assert doc["boot"] == first["boot"], (doc["boot"], first["boot"])
        common = [line for line in rapi_lines if line in ring]
        assert common, "no `rapi:` line of the console message is in /debug/log"
        # Reading on from the cursor: the same boot, never a restart.
        ws.send(0x1, json.dumps({"console": {"after": first["next"], "boot": first["boot"]}}).encode())
        more = wait_until(lambda: (lambda m: m if m["next"] > first["next"] else None)(_next_console(ws)),
                          timeout_s=15, what="a console message after the cursor", step_s=0)
        assert more["restarted"] is False and more["boot"] == first["boot"], more
        assert TEST_PIN not in first["text"] + more["text"]
    finally:
        ws.close()


def test_scenario_command_refused_when_the_option_is_off(unit):
    """With an installer session and the option off, a command is 409 `console_disabled`, no `$GE` frame reaches the
    relay (the unit's own resync read `$GE` before this test starts), and the refusal is logged without any of the
    typed text and never queued."""
    relay_before = len(_relay_events(unit["relay_log"].read_text()))
    status, doc = _command(unit, "$GE")
    assert (status, doc["error"]["code"]) == (409, "console_disabled"), (status, doc)
    status, doc = _command(unit, "$GE zqtyped")
    assert (status, doc["error"]["code"]) == (409, "console_disabled"), (status, doc)
    time.sleep(2)
    new = _relay_events(unit["relay_log"].read_text())[relay_before:]
    assert not [b for k, _, b in new if k == "cmd" and b.startswith("GE")], f"a `$GE` reached the relay: {new}"
    log = wait_until(lambda: (lambda t: t if "installer refused console_disabled" in t else None)(_log(unit)),
                     timeout_s=5, what="the refusal line", step_s=0.2)
    assert "queued" not in log and "zqtyped" not in log, "refused, yet queued or shown"


def test_scenario_read_answered(unit):
    """Option on, `$GE` answered `ok` with the controller's reply escaped, `effect` none; the log links the request
    and its frame: `queued`, `sent seq <SS>` right before the TX line of that sequence id, then `ok`."""
    _toggle(unit, True)
    status, doc = _command(unit, "$ge")
    assert status == 200, (status, doc)
    assert (doc["command"], doc["outcome"], doc["effect"]) == ("$GE", "ok", "none"), doc
    assert re.fullmatch(r"[\x20-\x7e]+", doc["reply"]), doc
    request = doc["id"]
    text = wait_until(lambda: (lambda t: t if f"console: #{request} ok" in t else None)(_log(unit)),
                      timeout_s=5, what="the outcome line", step_s=0.2)
    lines = text.splitlines()
    sent = next(i for i, l in enumerate(lines) if f"console: #{request} sent seq " in l)
    seq = lines[sent].rsplit(" ", 1)[1]
    # The TX line follows on the same core (a core-0 line may come in between).
    assert any(re.search(rf"rapi: \d+ TX \$GE :{seq}\^", l) for l in lines[sent + 1:sent + 4]), lines[sent:sent + 4]
    assert any(f"console: #{request} installer $GE queued" in l for l in lines[:sent]), "no queued line before"


def test_scenario_forbidden_command_refused_even_when_enabled(unit):
    """With the option on, `$FF G 0` is 422 `forbidden`: no `$FF` frame at the relay, and the log shows only the
    command code of the refused text (design D7)."""
    relay_before = len(_relay_events(unit["relay_log"].read_text()))
    for text in ("$FF G 0", "zqtyped hello"):
        status, doc = _command(unit, text)
        assert (status, doc["error"]["code"]) == (422, "command_refused"), (text, status, doc)
    time.sleep(1)
    new = _relay_events(unit["relay_log"].read_text())[relay_before:]
    assert not [b for k, _, b in new if k == "cmd" and b.startswith("FF")], new
    log = wait_until(lambda: (lambda t: t if re.search(r"console: #\d+ installer refused forbidden \$FF\r?$", t, re.M)
                              and re.search(r"console: #\d+ installer refused [a-z_]+ \r?$", t, re.M) else None)(
        _log(unit)), timeout_s=5, what="both refusal lines (`$FF`, and nothing of the typed text)", step_s=0.2)
    assert "zqtyped" not in log, "typed text reached the log"
    _toggle(unit, False)
    # The console output drains asynchronously.
    wait_until(lambda: re.search(r"console: rapi_console off \(installer\)", _log(unit)), timeout_s=5,
               what="the logged change", step_s=0.2)
