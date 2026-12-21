"""L2: spec `firmware-runtime` "Stalled core seen by a WebSocket client" (change m1-firmware-integration, task 5.8,
design D6), on the chain of test_smoke_chain.py: esp-emu with the `test` image, nova-rapi-relay with `--augment`
and the OpenEVSE_Emulator simulator, so the link is up and the charger's status and measurements are known (state A,
no vehicle). A WebSocket client is connected, then the `test-hooks` route `POST /debug/stall` stops the control
turn for 6 s (core 1 publishes nothing meanwhile).

What is checked: the client receives a state with status `unknown` and every measurement stale while the core is
still stalled, and the guest logged that state's snapshot age at serve time (`events.rs`, test images only) at no
more than 2500 ms; once the stall ends the stream shows the charger again. Durations come from the guest's own
clock. L2: emulated cores, UART and network, a simulated controller.

Needs what test_smoke_chain.py needs (esp-emu, docker, the relay), plus NOVA_L2_HTTP=1 and NOVA_L2_STA_JOIN (the
station on esp-emu's network). Logs in `artifacts/events-chain/`.
"""
import os
import re
import time
from pathlib import Path

import pytest

from test_http import http_request, wait_until
from test_smoke_chain import chain  # noqa: F401  (the fixture, with this module's `artifacts`)
from ws_client import Closed, WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(not os.environ.get("NOVA_L2_STA_JOIN"), reason="NOVA_L2_STA_JOIN not set (no HTTP)"),
]

HOST = "10.0.2.2"
JSON = {"Content-Type": "application/json"}
STALL_MS = 6000
# api::state::SNAPSHOT_MAX_AGE_MS + api::ws::STATE_MIN_INTERVAL_MS + api::ws::POLL_PERIOD_MS (the spec's bound).
SHOWN_WITHIN_MS = 2500
OUTDATED = re.compile(r"^\s*(\d+) INFO .*ws (\d+): state sent on a (\d+) ms old snapshot", re.M)


@pytest.fixture(scope="module")
def artifacts() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "events-chain"
    base.mkdir(parents=True, exist_ok=True)
    for stale in ("relay.log", "emu.log", "heap.txt"):  # the relay appends: start each run clean
        (base / stale).unlink(missing_ok=True)
    return base


def _state(port: int) -> dict | None:
    status, _, doc = http_request(port, "GET", "/api/v1/state", host=HOST, timeout=10)
    return doc if status == 200 else None


def _measurements(state: dict) -> dict:
    return {k: v for k, v in state["measurements"].items() if isinstance(v, dict)}  # `voltage_source` is a string, not a measurement


def test_scenario_stalled_core_seen_by_a_websocket_client(chain):
    port = chain["http_port"]
    live = wait_until(lambda: (s := _state(port)) and s["link"] == "up" and s["status"]["kind"] != "unknown" and s,
                      timeout_s=90, what="the link up with a known status", step_s=1.0)
    assert _measurements(live), f"no measurement to show as stale: {live}"

    deadline = time.monotonic() + 10
    while True:
        try:
            client = WsClient.connect(port, host=HOST)
            break
        except (ConnectionError, Closed):
            assert time.monotonic() < deadline, "no WebSocket connection"
            time.sleep(0.5)
    try:
        first = client.recv_json()
        assert first["type"] == "state" and first["state"]["status"]["kind"] != "unknown", first
        logged_before = len(OUTDATED.findall(chain["emu_log"].read_text(errors="replace")))

        status, _, doc = http_request(port, "POST", "/debug/stall", host=HOST, headers=JSON,
                                      body=f'{{"ms": {STALL_MS}}}'.encode())
        assert status == 200, (status, doc)
        asked = time.monotonic()
        while True:
            msg = client.recv_json(timeout=STALL_MS / 1000)
            if msg["type"] == "state" and msg["state"]["status"]["kind"] == "unknown":
                break
        received = time.monotonic()
        assert received - asked < STALL_MS / 1000, "the unknown state came only after the stall"
        shown = _measurements(msg["state"])
        assert shown and all(v["stale"] for v in shown.values()), msg

        # The guest's own figure: the snapshot age when that first outdated state was rendered.
        lines = wait_until(lambda: OUTDATED.findall(chain["emu_log"].read_text(errors="replace"))[logged_before:],
                           timeout_s=10, what="the guest's outdated-state log line", step_s=0.5)
        age_ms = int(lines[0][2])
        print(f"first outdated state sent on a {age_ms} ms old snapshot, {received - asked:.2f} s after the stall "
              f"was asked (host clock)")
        assert 1000 < age_ms <= SHOWN_WITHIN_MS, lines

        # The stall ends: the stream shows the charger again.
        while True:
            msg = client.recv_json(timeout=STALL_MS / 1000 + 5)
            if msg["type"] == "state" and msg["state"]["status"]["kind"] != "unknown":
                break
    finally:
        client.close()
