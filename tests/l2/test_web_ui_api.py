"""L2: what the Web UI reads from the firmware (change `m1-web-ui`, task 3.5; specs `local-api` "The event stream keeps
idle clients informed" (Idle charger), "Info reports the controller firmware and the network", the new state fields
of design D9 A1-A4, A10 and the `info` stream message A11), on the full chain of `test_reset.chain_unit` (esp-emu with
the `test` image, nova-rapi-relay with `--augment`, the OpenEVSE_Emulator simulator, a vehicle charging at 16 A) so
the state is real. L2 evidence only: emulated cores, UART and network.

Scans and `busy` during a connect attempt are `test_wifi_scan.py`; the CSP header on `/` and on an error under a UI
path is `test_assets.py` (`test_scenario_ui_shell`, `test_scenario_ui_responses_stay_off_the_api_surface`,
`test_scenario_rebinding_host_on_the_ui`), and the free heap with 1 to 4 streams is `test_events.py` and
`test_stream_heap.py`.

Here:
- the new state and info fields on the real unit;
- the `info` message is the second message of every connection, and equals `GET /api/v1/info`;
- `installer.limits_rev` rises after an installer PUT and stays put after a refused one (design D17);
- `scenario_idle_charger` on the real stream (a state at least every 5 s per client, measured on the guest's clock);
- the heap low-water with 4 WebSocket clients and 3 concurrent state GETs (`/debug/stats`), written to
  `artifacts/web-ui-api/heap.json` for design D9.

Switched on by NOVA_L2_HTTP=1 (and NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1 for the chain), esp32s3 only.
"""
import json
import os
import threading
import time
from pathlib import Path

import pytest

from margins import EMU_SLACK_S
from test_http import STATION, chip, http_request, image, wait_until  # noqa: F401
from test_reset import _state, chain_unit
from ws_client import Closed, HandshakeRefused, WsClient

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

JSON = {"Content-Type": "application/json"}
LIMITS = "/api/v1/installer/limits"
MAX_CLIENTS = 4  # api::ws::MAX_CLIENTS (design D19)
# api::ws::STATE_MAX_INTERVAL_MS (gaps are in guest seconds); `EMU_SLACK_S` for the delivery of a message.
STATE_MAX_INTERVAL_S = 5.0
# The share of resets tolerated among the attempts of the concurrent GETs. Basis: four L2 runs of this test on the
# esp32s3 `test` image (2026-12-14) gave 12.2 % (131 of 1,074), 11.7 % (122 of 1,047), 16.7 % (144 of 860) and 14.3 %
# (135 of 945); 20 % is the worst run plus about 3 points. It is a regression tripwire for the residual of design D19
# (F5), not a requirement: a real client has one request in flight.
RESET_SHARE = 0.2


@pytest.fixture(scope="module")
def artifacts() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "web-ui-api"
    base.mkdir(parents=True, exist_ok=True)
    return base


@pytest.fixture(scope="module")
def unit(image, chip, artifacts):
    with chain_unit(image, artifacts / "chain", emu_timeout="900s") as u:
        yield u


def _connect(port: int) -> WsClient:
    deadline = time.monotonic() + 10
    while True:
        try:
            return WsClient.connect(port, host=STATION)
        except (ConnectionError, Closed, HandshakeRefused):
            assert time.monotonic() < deadline, "no WebSocket connection"
            time.sleep(0.5)


def _next_state(client: WsClient, timeout_s: float = 15) -> dict:
    """The next `state` message of a stream (`info` and other messages on the way are skipped)."""
    deadline = time.monotonic() + timeout_s
    while True:
        message = client.recv_json(timeout=max(0.1, deadline - time.monotonic()))
        if message["type"] == "state":
            return message["state"]


def _stats(port: int) -> dict:
    status, _, doc = http_request(port, "GET", "/debug/stats", host=STATION, timeout=10)
    assert status == 200, (status, doc)
    return doc


def test_scenario_new_state_and_info_fields(unit):
    """Design D9 A1-A6 (revised by m2-phases-energy-meter): the state carries Nova's own `energy` object
    (`session_wh`, `session_charge_time_s`, `session_open`, `total_wh`) and `measurements.power_w` (the old
    `charge_time_s`, `lifetime_energy_wh` and `session_energy_wh` are gone), `vehicle_connected`, the seven
    `limits.caps` members and both installer revisions; the info carries the controller's `$GV` strings and the
    network (the station's SSID, address and signal, no access point on this station-only unit), never a password."""
    port = unit["port"]
    state = wait_until(lambda: (s := _state(port)) and s["vehicle_connected"] is True and s, timeout_s=60,
                       what="the vehicle seen as connected")
    for gone in ("session_energy_wh", "lifetime_energy_wh", "charge_time_s"):
        assert gone not in state["measurements"], (gone, state["measurements"])
    assert "power_w" in state["measurements"], state["measurements"]
    assert set(state["energy"]) == {"session_wh", "session_charge_time_s", "session_open", "total_wh"}, state["energy"]

    def charge_time() -> int | None:
        energy = _state(port)["energy"]
        assert all(isinstance(energy[k], int) and not isinstance(energy[k], bool)
                   for k in ("session_wh", "session_charge_time_s", "total_wh")), energy
        return energy["session_charge_time_s"] if energy["session_open"] else None

    # A charge is running (`chain_unit`): the charge time is a whole number of seconds and rises with it.
    first = wait_until(lambda: (v := charge_time()) is not None and v + 1, timeout_s=60, what="a charge time") - 1
    wait_until(lambda: (now := charge_time()) is not None and now > first, timeout_s=60,
               what=f"the charge time rising above {first} s")
    assert set(state["limits"]["caps"]) == {"comms_loss", "cable", "controller_max", "installer", "user",
                                           "load_shedding", "solar"}, state["limits"]
    # The installer cap is the stored maximum, whatever test ran before (the unit is commissioned at 16 A).
    status, _, stored = http_request(port, "GET", LIMITS, headers=unit["auth"])
    assert status == 200, (status, stored)
    caps = _state(port)["limits"]["caps"]
    assert caps["installer"] == stored["max_current_ma"], (caps, stored)
    assert isinstance(caps["user"], int), caps
    assert isinstance(state["installer"]["limits_rev"], int) and isinstance(state["installer"]["system_rev"], int)

    status, _, info = http_request(port, "GET", "/api/v1/info", host=STATION)
    assert status == 200 and info["api_version"] == "1.1", (status, info)
    assert set(info["controller"]) == {"firmware", "rapi", "health"} and all(info["controller"].values()), info["controller"]
    station = info["network"]["station"]
    assert station["ssid"] == "myssid" and station["ipv4"] == STATION and -127 <= station["rssi_dbm"] <= 0, info
    assert info["network"]["access_point"] is None, info
    assert "password" not in json.dumps(info).lower() and "psk" not in json.dumps(info).lower(), info


def test_scenario_info_is_the_second_stream_message(unit):
    """Design D9 A11 and D16: the first message is the state, the second is `info`, and its document is the one
    `GET /api/v1/info` answers, on every connection."""
    port = unit["port"]
    status, _, rest = http_request(port, "GET", "/api/v1/info", host=STATION)
    assert status == 200, (status, rest)
    for _ in range(2):
        client = _connect(port)
        try:
            first, second = client.recv_json(timeout=10), client.recv_json(timeout=10)
            assert first["type"] == "state" and second["type"] == "info", (first["type"], second["type"])
            doc = second["info"]
            assert set(doc) == set(rest), (sorted(doc), sorted(rest))
            for stable in ("api_version", "device_id", "hostname", "controller", "firmware_version", "build"):
                assert doc[stable] == rest[stable], (stable, doc[stable], rest[stable])
            # The signal may move by a dB between the two reads; the rest of the network view does not.
            assert doc["network"]["station"]["ssid"] == rest["network"]["station"]["ssid"], doc["network"]
            assert doc["network"]["station"]["ipv4"] == rest["network"]["station"]["ipv4"], doc["network"]
        finally:
            client.close()


def test_scenario_limits_rev_rises_after_an_installer_put(unit):
    """Design D17, A10: an installer PUT that changes the limits raises `installer.limits_rev` (the stored value is
    read back through the state's `limits_rev` once the control turn publishes it); a PUT that is refused changes
    nothing; the system revision is not touched by a limits PUT."""
    port, auth = unit["port"], unit["auth"]
    before = _state(port)["installer"]
    try:
        status, _, doc = http_request(port, "PUT", LIMITS, headers={**JSON, **auth}, body=b'{"max_current_ma": 15000, "phases": 1}')
        assert status == 200 and doc["max_current_ma"] == 15_000 and doc["saved"] is True, (status, doc)
        after = wait_until(lambda: (s := _state(port)["installer"])["limits_rev"] > before["limits_rev"] and s,
                           timeout_s=15, what="limits_rev rising", step_s=0.25)
        assert after["system_rev"] == before["system_rev"], (before, after)

        settled = _state(port)["installer"]["limits_rev"]
        status, _, doc = http_request(port, "PUT", LIMITS, headers={**JSON, **auth}, body=b'{"max_current_ma": 100000, "phases": 1}')
        assert status == 422, (status, doc)
        # A state published after the refusal (a stream opened now: its first state is the snapshot, the next one a
        # publication of the control turn that follows the refused PUT) still carries the settled revision.
        client = _connect(port)
        try:
            _next_state(client)
            later = _next_state(client)
        finally:
            client.close()
        assert later["installer"]["limits_rev"] == settled, "a refused PUT raised the revision"
        assert _state(port)["installer"]["limits_rev"] == settled, "a refused PUT raised the revision"
    finally:
        # The other tests of this module run on the unit as commissioned (16 A).
        status, _, doc = http_request(port, "PUT", LIMITS, headers={**JSON, **auth}, body=b'{"max_current_ma": 16000, "phases": 1}')
        assert status == 200 and doc["max_current_ma"] == 16_000, (status, doc)


def test_scenario_idle_charger(unit):
    """Spec `local-api` "Idle charger" on the real stream: with nothing changing for 21 s (the control turn's own
    publication period is the only source of change on a steady charge) every one of two connected clients receives at
    least 4 state messages, and no two consecutive states of a client are further apart than 5 s of the guest's clock
    plus `EMU_SLACK_S` for the delivery. The gaps are read on the host clock and converted: the guest's uptime
    (`/debug/stats`, as `test_isolation.py`) is read at both ends of the window and a host gap is scaled by guest
    seconds per host second, since esp-emu does not run at real time. A client thread that dies fails the test."""
    port = unit["port"]
    clients = [_connect(port), _connect(port)]
    try:
        stamps: list[list[float]] = [[], []]
        died: list[str] = []

        def read(index: int, until: float) -> None:
            client = clients[index]
            try:
                while time.monotonic() < until:
                    try:
                        message = client.recv_json(timeout=max(0.1, until - time.monotonic()))
                    except TimeoutError:
                        return  # the window is over
                    if message["type"] == "state":
                        stamps[index].append(time.monotonic())
            except Exception as e:  # noqa: BLE001 - whatever ends the reader is the test's failure
                died.append(f"client {index}: {e!r}")

        uptime_from, host_from = _stats(port)["uptime_ms"], time.monotonic()
        until = host_from + 21
        readers = [threading.Thread(target=read, args=(i, until)) for i in range(2)]
        for thread in readers:
            thread.start()
        for thread in readers:
            thread.join()
        uptime_to, host_to = _stats(port)["uptime_ms"], time.monotonic()
        assert not died, died
        guest_per_host = (uptime_to - uptime_from) / 1000 / (host_to - host_from)
        assert guest_per_host > 0, (uptime_from, uptime_to)
        for index, times in enumerate(stamps):
            assert len(times) >= 4, f"client {index} got {len(times)} states in 21 s"
            gaps = [(b - a) * guest_per_host for a, b in zip(times, times[1:])]
            print(f"client {index}: longest gap between states {max(gaps):.2f} guest s (spec {STATE_MAX_INTERVAL_S:.0f} s)")
            assert max(gaps) <= STATE_MAX_INTERVAL_S + EMU_SLACK_S, (
                f"client {index} waited {max(gaps):.1f} guest s (x{guest_per_host:.2f} guest per host s): {gaps}")
    finally:
        for client in clients:
            client.close()


def test_scenario_heap_with_four_streams_and_three_concurrent_state_gets(unit, artifacts):
    """Four WebSocket clients are connected and three threads read `GET /api/v1/state` back to back for 20 s: every
    answer is 200 or a JSON 503 `busy`/`too_many_clients`; a connection reset is tolerated up to `RESET_SHARE` of the
    attempts (the documented residual of design D19, F5, counted and recorded); anything else (a timeout, another
    exception, a plain-text answer such as picoserve's own 503, another status) fails. The four streams keep running,
    and the heap low-water (`/debug/stats`) is recorded for design D9 against the 32 KiB floor (`HEAP_FLOOR_BYTES`)."""
    port = unit["port"]
    time.sleep(6)  # connections that just closed hold their request buffer a while (test_events.py)
    idle = _stats(port)["heap"]
    clients = [_connect(port) for _ in range(MAX_CLIENTS)]
    answers: list[int] = []
    resets: list[str] = []
    unexpected: list = []
    try:
        for client in clients:
            assert client.recv_json(timeout=10)["type"] == "state"
        time.sleep(6)
        four_streams = _stats(port)["heap"]
        stop = time.monotonic() + 20

        def hammer() -> None:
            while time.monotonic() < stop:
                try:
                    status, _, doc = http_request(port, "GET", "/api/v1/state", host=STATION, timeout=10)
                except ConnectionResetError as e:  # includes `http.client.RemoteDisconnected`
                    # The documented residual (design D19, F5): a request that finds every connection task busy
                    # (one that just closed lingers up to 1 s) is reset by smoltcp. Counted, not hidden.
                    resets.append(repr(e))
                    time.sleep(0.25)
                    continue
                except Exception as e:  # noqa: BLE001 - a timeout, a protocol error, a bad body: all are failures
                    unexpected.append(repr(e))
                    time.sleep(0.25)
                    continue
                # `doc` is None for a plain-text body (picoserve's own refusals): not the unit's JSON error.
                if status == 200 and doc is not None:
                    answers.append(status)
                elif status == 503 and doc is not None and doc.get("error", {}).get("code") in ("busy", "too_many_clients"):
                    answers.append(status)
                else:
                    unexpected.append((status, doc))

        threads = [threading.Thread(target=hammer) for _ in range(3)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        assert not unexpected, unexpected[:10]
        attempted = len(answers) + len(resets)
        assert len(resets) <= RESET_SHARE * attempted, (len(resets), attempted)
        assert answers.count(200) > 0, answers
        for client in clients:
            client.ping()
        loaded = _stats(port)
        figures = {"free_idle": idle["free"], "free_four_streams": four_streams["free"],
                   "free_after_the_gets": loaded["heap"]["free"], "min_free": loaded["heap"]["min_free"],
                   "state_gets_attempted": attempted, "state_gets_answered": len(answers),
                   "state_gets_200": answers.count(200), "state_gets_503": len(answers) - answers.count(200),
                   "state_gets_reset": len(resets),
                   "main_stack_used": loaded["stack"]["main_used"], "main_stack_total": loaded["stack"]["main_total"]}
        (artifacts / "heap.json").write_text(json.dumps(figures, indent=2))
        print("heap with 4 streams and 3 concurrent state GETs:", figures)
        assert loaded["heap"]["min_free"] >= 32 * 1024, figures
    finally:
        for client in clients:
            client.close()
