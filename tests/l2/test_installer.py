"""L2: the installer path of firmware/esp32 (change m1-firmware-integration, task 5.5, design D5 "Installer PUT
limits", D3; m1-api-v1 spec `local-api` "Installer limits resource applies in place": "Commissioning sets the
running limit", "Installer lowers the maximum through the API").

Chain: the simulator (OpenEVSE_Emulator) behind nova-rapi-relay `--augment`, esp-emu with the firmware's station on
esp-emu's network and `hostfwd` to its port 80, and an `nvs` image of a claimed, not commissioned unit (the test PIN
of nvs_support, no installer record). Nova's console and the relay's frame log are the oracles.

The installer routes are driven as a client would: a login with that PIN (`POST /api/v1/auth/login`, task 5.6)
opens one session for the module, and every installer request carries its token. Without one, the same routes are
401 before the body is read. The `config-delay` hook (design D13) holds a write up for the busy scenario.

What this proves is the emulated chain only (esp-emu, a simulated controller, the relay's heartbeat); the real
controller's answer to `$SC` and the classic ESP32 are L3. Switched on by NOVA_L2_HTTP=1 and NOVA_L2_CONTROL=1
(ci-run.sh sets both for `nova` images), esp32s3 only (on the classic chip esp-emu 1.5.0 never returns from
`WifiController::new`). Logs in `artifacts/installer/`.
"""
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time
import uuid
from pathlib import Path

import pytest

from nvs_support import TEST_PIN, copy_with_nvs, nova_nvs_image
from test_http import STATION, _info_ok, http_request, wait_until
from test_smoke_chain import (AUGMENT, RELAY_DIR, SIM_IMAGE, _control, _free_port, _relay_events, _sim_answers, _spawn,
                              _stop, _wait_relay_connected)

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

JSON = {"Content-Type": "application/json"}
LIMITS = "/api/v1/installer/limits"
SYSTEM = "/api/v1/installer/system"
# One control cycle: the longest a control turn waits with nothing to do (`control::PUBLISH_PERIOD_MS`, design D4).
CONTROL_CYCLE_MS = 500
# Device log lines: `<ms> INFO  <target>: <message>`.
_LINE_MS = re.compile(r"^\s*(\d+) ")
_TX_SC = re.compile(r"rapi: \d+ TX [$~]SC (\d+) V")


def _missing(reason: str) -> None:
    if os.environ.get("NOVA_L2_STRICT") == "1":
        pytest.fail(reason)
    pytest.skip(reason)


@pytest.fixture(scope="module")
def unit():
    """A claimed, not commissioned unit on the full chain, answering HTTP, with the RAPI link up and one installer
    session open (its `Authorization` header in `auth`)."""
    image = Path(os.environ.get("NOVA_L2_IMAGE", ""))
    if not image.is_file():
        _missing(f"firmware image not found: {image} (set NOVA_L2_IMAGE)")
    for tool in ("esp-emu", "docker", "cargo"):
        if shutil.which(tool) is None:
            _missing(f"{tool} not on PATH")
    chip = os.environ.get("NOVA_L2_CHIP") or ("esp32s3" if "esp32s3" in image.name else "esp32")
    if chip != "esp32s3":
        pytest.skip("esp32 emu image: esp-emu never returns from WifiController::new, no network task runs")
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "installer"
    shutil.rmtree(workdir, ignore_errors=True)
    workdir.mkdir(parents=True)
    nvs = nova_nvs_image(workdir, "claimed", ["--fixture", "l2", "--hostname", "nova-l2", "--sntp-server", ""])
    flash = copy_with_nvs(image, workdir, "claimed", nvs)

    sim_port, uart_port, relay_ctl, emu_ctl, http_port = (_free_port() for _ in range(5))
    name = f"nova-l2-sim-{uuid.uuid4().hex[:8]}"
    procs: list[subprocess.Popen] = []
    emu_log, relay_log = workdir / "emu.log", workdir / "relay.log"
    try:
        subprocess.run(["docker", "run", "-d", "--rm", "--name", name, "-p", f"127.0.0.1:{sim_port}:8023",
                        "-e", "SERIAL_MODE=tcp", SIM_IMAGE], check=True, capture_output=True, timeout=120)
        deadline = time.monotonic() + 30
        while not _sim_answers(sim_port):
            assert time.monotonic() < deadline, "simulator did not answer $GV within 30 s"
            time.sleep(0.5)
        # The chip is held in reset until the relay has both sides (test_smoke_chain.py `chain`).
        emu = _spawn(["esp-emu", "--chip", chip, "--firmware", str(flash), "--uart1-tcp", f"127.0.0.1:{uart_port}",
                      "--timeout", "400s", "--net", f"user,net=10.0.2.0/24,hostfwd=tcp:127.0.0.1:{http_port}-:80",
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
        status, _, doc = http_request(http_port, "POST", "/api/v1/auth/login", headers=JSON,
                                      body=json.dumps({"pin": TEST_PIN}).encode())
        assert status == 200, (status, doc)
        auth = {"Authorization": f"Bearer {doc['token']}"}
        yield {"port": http_port, "emu_log": emu_log, "relay_log": relay_log, "auth": auth}
    finally:
        for p in reversed(procs):
            _stop(p)
        subprocess.run(["docker", "rm", "-f", name], capture_output=True, timeout=60)


def _state(port: int) -> dict:
    status, _, doc = http_request(port, "GET", "/api/v1/state")
    assert status == 200, (status, doc)
    return doc


def _put(unit, max_ma: int, phases: int = 1) -> tuple[int, dict]:
    """`phases` is required by `PUT installer/limits` (m2-phases-energy-meter D9)."""
    status, _, doc = http_request(unit["port"], "PUT", LIMITS, headers={**JSON, **unit["auth"]},
                                  body=json.dumps({"max_current_ma": max_ma, "phases": phases}).encode())
    return status, doc


def _stored(doc: dict, max_ma: int, phases: int = 1) -> dict:
    """`doc`, the 200 body of an applied, saved PUT, after checking it: `phases_defaulted` is the manager's provenance
    (a PUT stored before the image mark is a v1 record and stays defaulted, m2-phases-energy-meter safety review S.2;
    which side of the mark a PUT falls on depends on the unit's age, so only its type is checked here and the L1
    handler tests pin the rule); every other field is exact."""
    assert isinstance(doc.get("phases_defaulted"), bool), doc
    return {"max_current_ma": max_ma, "phases": phases, "phases_defaulted": doc["phases_defaulted"], "saved": True,
            "apply_pending": False}


def _get(unit, path: str = LIMITS) -> dict:
    status, _, doc = http_request(unit["port"], "GET", path, headers=unit["auth"])
    assert status == 200, (path, status, doc)
    return doc


def _log(unit) -> str:
    return unit["emu_log"].read_text(errors="replace")


def _verdict_ms(text: str, max_ma: int, commissioning: bool) -> tuple[int, int]:
    """Device ms and log offset of the `config` task's verdict for `max_ma` (design D5: every completion logged)."""
    pattern = re.compile(rf"config: InstallerStored \{{ ticket: Some\(\w+\(\d+\)\), max_ma: {max_ma}, phases: \d, "
                         rf"commissioning: {str(commissioning).lower()} \}}")
    for m in pattern.finditer(text):
        line_start = text.rfind("\n", 0, m.start()) + 1
        return int(_LINE_MS.match(text[line_start:]).group(1)), m.end()
    raise AssertionError(f"no stored verdict for {max_ma} mA (commissioning {commissioning})")


def _sc_frames_after(text: str, offset: int) -> list[tuple[int, int]]:
    """(device ms, amps) of every `$SC n V` Nova wrote after `offset` in its console."""
    out = []
    for line in text[offset:].splitlines():
        if (m := _TX_SC.search(line)) and (ms := _LINE_MS.match(line)):
            out.append((int(ms.group(1)), int(m.group(1))))
    return out


def test_installer_routes_need_a_session(unit):
    """The real routes are wired to `InstallerAuth::authorize`: on a claimed unit, no session is 401 before the body
    is read (an invalid body is not 422), on GET and PUT, for limits and system."""
    port = unit["port"]
    for method, path, body in (("GET", LIMITS, b""), ("PUT", LIMITS, b'{"max_current_ma": 100000, "phases": 1}'),
                               ("GET", SYSTEM, b""), ("PUT", SYSTEM, b'{"hostname": 5}')):
        for auth in ({}, {"Authorization": "Bearer " + "0" * 32}):
            status, _, doc = http_request(port, method, path, headers={**JSON, **auth}, body=body)
            assert (status, doc["error"]["code"]) == (401, "unauthorized"), (method, path, auth, status, doc)
    assert _get(unit)["max_current_ma"] is None, "the 401s changed nothing"


def test_scenario_commissioning_then_a_decrease(unit):
    """A commissioning PUT of 32000 mA, then a decrease to 16000 mA: each is answered 200 with the value saved and
    applied, `$SC` at the new maximum is the next current frame Nova writes after the verdict, within one control
    cycle of it, and `GET installer/limits` and the state agree with the current applied."""
    port = unit["port"]
    before = _state(port)
    assert before["installer"]["commissioned"] is False and before["limits"]["installer_max_ma"] == 0, before
    assert before["limits"]["permanent_ma"] == 6000, before  # a fresh unit's user limit

    # Commissioning: the running permanent limit becomes the maximum, not 6000 mA.
    _apply(unit, 32_000, commissioning=True)
    state = _published(port, 32_000)
    limits = state["limits"]
    assert state["installer"]["commissioned"] is True, state
    assert (limits["permanent_ma"], limits["user_limit_ma"]) == (32_000, 32_000), limits

    # The decrease: the user limit follows it down (clamped, charge-control D12).
    offset = _apply(unit, 16_000, commissioning=False)
    limits = _published(port, 16_000)["limits"]
    assert limits["permanent_ma"] == 16_000 and limits["permitted_ma"] <= 16_000, limits
    time.sleep(2)  # a few control cycles: nothing raises it again
    later = _sc_frames_after(_log(unit), offset)
    assert all(a <= 16 for _, a in later), f"a current above the new maximum was sent: {later}"
    assert _get(unit)["max_current_ma"] == 16_000


def _published(port: int, max_ma: int) -> dict:
    """The state once it shows `max_ma` as the installer maximum. The control turn publishes at least every
    `CONTROL_CYCLE_MS` and not on an installer apply (design D4 steps 4 and 7), so the state may lag the 200 by up to
    one cycle (host-side bound: four cycles, for esp-emu and HTTP round trips on a loaded machine)."""
    return wait_until(lambda: (lambda s: s if s["limits"]["installer_max_ma"] == max_ma else None)(_state(port)),
                      timeout_s=4 * CONTROL_CYCLE_MS / 1000, what=f"the state showing {max_ma} mA", step_s=0.05)


def _apply(unit, max_ma: int, commissioning: bool) -> int:
    """PUT `max_ma`; check the 200, that the next `$SC` Nova writes after the `config` task's verdict is at `max_ma`
    and comes within one control cycle of it, that the relay forwarded it, and that `GET installer/limits` agrees
    with the current applied. Returns the console offset just after the verdict."""
    amps = max_ma // 1000
    status, doc = _put(unit, max_ma)
    assert (status, doc) == (200, _stored(doc, max_ma)), (status, doc)

    def sent():
        text = _log(unit)  # the console drains asynchronously: the verdict line may still be on its way
        try:
            return text if _sc_frames_after(text, _verdict_ms(text, max_ma, commissioning)[1]) else None
        except AssertionError:
            return None

    text = wait_until(sent, timeout_s=10, what=f"a `$SC` after the verdict for {max_ma} mA", step_s=0.2)
    verdict_ms, offset = _verdict_ms(text, max_ma, commissioning)
    first_ms, first_a = _sc_frames_after(text, offset)[0]
    print(f"{max_ma} mA: verdict at {verdict_ms} ms, `$SC {first_a} V` at {first_ms} ms")
    assert first_a == amps, f"the next current frame after the verdict is `$SC {first_a} V`, not {amps} A"
    assert first_ms - verdict_ms <= CONTROL_CYCLE_MS, f"`$SC {amps} V` {first_ms - verdict_ms} ms after the verdict"
    # The relay forwarded it to the controller (its log is written a little later).
    wait_until(lambda: any(k == "cmd" and b == f"SC {amps} V" for k, _, b in _relay_events(
        unit["relay_log"].read_text())), timeout_s=5, what=f"`$SC {amps} V` forwarded by the relay", step_s=0.2)
    got = _get(unit)
    assert got == doc and got["max_current_ma"] == first_a * 1000, (got, first_a)
    return offset


def test_scenario_invalid_installer_value(unit):
    """A PUT of 100000 mA is 422 `invalid_field` on `max_current_ma`, and the maximum and the frames stay as they
    were (runs after the decrease above: 16000 mA)."""
    before = _get(unit)
    status, doc = _put(unit, 100_000)
    assert (status, doc["error"]["code"], doc["error"]["field"]) == (422, "invalid_field", "max_current_ma"), doc
    assert _get(unit) == before
    # The phase count is required (400) and is 1 or 3 (422): m2-phases-energy-meter D9.
    port = unit["port"]
    status, _, doc = http_request(port, "PUT", LIMITS, headers={**JSON, **unit["auth"]},
                                  body=b'{"max_current_ma": 16000}')
    assert (status, doc["error"]["code"]) == (400, "invalid_body"), (status, doc)
    status, _, doc = http_request(port, "PUT", LIMITS, headers={**JSON, **unit["auth"]},
                                  body=b'{"max_current_ma": 16000, "phases": 2}')
    assert (status, doc["error"]["code"], doc["error"]["field"]) == (422, "invalid_field", "phases"), (status, doc)
    assert _get(unit) == before
    time.sleep(1)
    assert "max_ma: 100000" not in _log(unit), "the invalid value reached the config manager"


def test_concurrent_puts_one_is_refused_busy(unit):
    """Safety review of 5.5: the PUT lock is never queued on. While one PUT holds it (its write held up by the
    `config-delay` hook, so no verdict for about 2 s), a second PUT is answered 503 `busy` at once and nothing of it
    is staged; the first then gets its 200 and its value is the one applied."""
    port = unit["port"]
    status, _, doc = http_request(port, "POST", "/debug/config-delay", headers=JSON, body=b'{"ms": 2000}')
    assert status == 200, (status, doc)
    first = {}
    holder = threading.Thread(target=lambda: first.update(answer=_put(unit, 20_000)))
    try:
        time.sleep(0.6)  # the delay applies from the config task's next observation
        holder.start()
        time.sleep(0.3)  # the first PUT has staged and holds the lock until its verdict
        started = time.monotonic()
        status, doc = _put(unit, 18_000)
        took = time.monotonic() - started
        assert (status, doc["error"]["code"]) == (503, "busy"), (status, doc)
        assert took < 1.0, f"the refusal took {took:.3f} s: it waited for the lock"
        assert holder.is_alive(), "the first PUT ended before the second was refused: no contention tested"
    finally:
        http_request(port, "POST", "/debug/config-delay", headers=JSON, body=b'{"ms": 0}')
    holder.join(timeout=15)
    assert first.get("answer") == (200, _stored(first["answer"][1], 20_000)), first
    assert _get(unit)["max_current_ma"] == 20_000
    assert "max_ma: 18000" not in _log(unit), "the refused PUT reached the config manager"


def test_scenario_system_settings_with_a_session(unit):
    """`GET installer/system` with the session shows the provisioned settings, the Wi-Fi password only as set or
    not; a `PUT` of the same settings with another nominal voltage is 200 `restart_required` once the `config` task
    stored it, and the next `GET` shows the new voltage (applied at the next boot: nothing restarts here)."""
    before = _get(unit, SYSTEM)
    assert before["hostname"] == "nova-l2" and "wifi_psk" not in before, before
    voltage = 240_000 if before["nominal_voltage_mv"] != 240_000 else 230_000
    # The document carries no Wi-Fi field (m1-setup-network 4.5): the network is set only by `wifi-join`.
    update = {k: before[k] for k in ("hostname", "sntp_server", "extra_host_names")}
    body = json.dumps({**update, "nominal_voltage_mv": voltage}).encode()
    status, _, doc = http_request(unit["port"], "PUT", SYSTEM, headers={**JSON, **unit["auth"]}, body=body)
    assert (status, doc) == (200, {"restart_required": True}), (status, doc)
    assert _get(unit, SYSTEM) == {**before, "nominal_voltage_mv": voltage}


def test_scenario_wi_fi_fields_refused(unit):
    """Spec `local-api` "Wi-Fi fields refused" (m1-setup-network 4.5, I15): a system PUT that carries `wifi_ssid`, `wifi_psk`
    or both is 400 `invalid_body`, the answer holds no password, and nothing is stored: `GET installer/system` is
    unchanged and the system revision counter of the state did not move."""
    port, auth = unit["port"], {**JSON, **unit["auth"]}
    before = _get(unit, SYSTEM)
    rev = _state(port)["installer"]["system_rev"]
    base = {k: before[k] for k in ("hostname", "sntp_server", "extra_host_names", "nominal_voltage_mv")}
    secret = "refused-psk-4821"
    for extra in ({"wifi_ssid": "other-network"}, {"wifi_psk": secret}, {"wifi_ssid": "other-network", "wifi_psk": secret}):
        body = json.dumps({**base, **extra}).encode()
        status, _, doc = http_request(port, "PUT", SYSTEM, headers=auth, body=body)
        assert (status, doc["error"]["code"]) == (400, "invalid_body"), (extra, status, doc)
        assert secret not in json.dumps(doc), doc
    assert _get(unit, SYSTEM) == before
    assert _state(port)["installer"]["system_rev"] == rev
    assert secret not in _log(unit)
