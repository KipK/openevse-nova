"""L2: what a handshake costs the charger (change `m6-tls-client` task 3.2; specs `tls-client` "A handshake never
delays the charger" and "The stack keeps its margin with TLS", `config` "An Off while an encrypted connection opens").

Each unit is on the full chain (`test_reset.chain_unit`: simulated controller, relay, a vehicle plugged in) with
access by badge (so the simulated reader is polled), an MQTT broker, two event streams and a user record whose next
store collects (`nova-nvs --aged-for-installer-ma`), on two cores (`NOVA_L2_IMAGE`) and with the single-core image
(`NOVA_L2_SINGLE_IMAGE`). Here the collecting store, one unit each; test_tls_series.py has the repeated handshakes.

An Off is sent a chosen time after the ClientHello reaches the server, while the unit verifies a chain of three P-384
signatures with a P-384 proof. Its figure, `off_stored_ms`, runs on the guest's clock from the uptime read before the
connection was asked for to the store of the Off: it holds the TCP connection, the key, the ClientHello and the time
waited as well, so it is above the time from the Off to its store. One collecting store per unit: a boot each.

The times are NOT the board's. esp-emu computes these curves faster than the board does: A16 (4 MB v1.0, one core)
gives 828 ms for three P-384 signatures and 276 ms for the P-384 proof, about 1.28 s of computation in an opening with
its key and exchange, where the whole handshake takes about 0.8 s here, network included. Task 4.1 decides on the
board. L2 evidence only. Switched on as test_tls_client.py, with NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1.
"""
import contextlib
import json
import os
import threading
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing, state, stats, stats_reset, try_state
from mqtt_support import STACK_BOUND, Broker, main_stack_high_water, nvs_args, wait_state
from rfid_support import BADGE_A, CLEAR_MS, FAILED_LINE, UNKNOWN, UNKNOWN_LINE, guest_sleep, present, reader
from sntp_server import SntpServer
from test_flash_churn import stored_after, stores
from test_http import wait_until
from test_mqtt_off_store import _Stream
from test_reset import chain_unit
from test_smoke_chain import _control
from tls_support import GATEWAY, P384_ROOT, boots, connect, fixture, tls_server

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_SNTP") != "1", reason="NOVA_L2_SNTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

# The bounds of the specs.
OFF_STORED_MS = 2000
RAPI_GAP_MS = 2000
ONE_GO_US = 1_200_000
LAYOUTS = ("dual", "single")


def _artifacts() -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "tls-timing"
    base.mkdir(parents=True, exist_ok=True)
    return base


def _figures(name: str, figures: dict) -> None:
    line = f"3.2 {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


def _image(layout: str) -> Path:
    env = "NOVA_L2_IMAGE" if layout == "dual" else "NOVA_L2_SINGLE_IMAGE"
    path = Path(os.environ.get(env, ""))
    if not path.is_file():
        pytest_missing(f"{env}: no firmware image at {path}")
    return path


@contextlib.contextmanager
def _charger(layout: str, name: str):
    """The unit of the module docstring, its clock set and its image marked valid, two streams open."""
    image = _image(layout)
    port = int(os.environ.get("NOVA_L2_SNTP_PORT", "12123"))
    with Broker() as broker, SntpServer(port, ["good"]):
        args, secrets = nvs_args(broker)
        with chain_unit(image, _artifacts() / f"{layout}-{name}", emu_timeout="1500s", secrets=secrets,
                        nvs_args=("--sntp-server", GATEWAY, "--aged-for-installer-ma", "20000", "--with-energy",
                                  "--rfid", "required", *args)) as unit:
            wait_state(unit, "connected", 90)
            with tls_server(*fixture("server-rsa")) as server:
                wait_until(lambda: connect(unit, server.port)["error"] is None, timeout_s=300, step_s=3,
                           what="the clock set and a connection open")
            wait_until(lambda: stats(unit)["uptime_ms"] > 40_000, timeout_s=300, what="the image marked valid")
            present(unit, UNKNOWN)  # the reader is polled and reads
            streams = [_Stream(unit["port"]) for _ in range(2)]
            try:
                stats_reset(unit)
                yield unit
                assert not [s.ended for s in streams if s.ended], "an event stream ended"
                assert FAILED_LINE not in emu_log(unit), "a transfer with the reader failed"
                reader(unit)
                present(unit, BADGE_A)
            finally:
                for s in streams:
                    s.close()
                assert boots(emu_log(unit)) == 1 + unit.get("power_cuts", 0), "the unit restarted"


def _off_during(unit, after_ms: int) -> dict:
    """Mode Off `after_ms` (host) after the ClientHello of an all-P-384 handshake reached its server."""
    hello, answer = threading.Event(), {}
    with tls_server(*fixture("server-p384"), hello=hello) as server:
        mark = len(emu_log(unit))
        began = stats(unit)["uptime_ms"]
        call = threading.Thread(target=lambda: answer.update(connect(unit, server.port, authority=P384_ROOT)))
        call.start()
        assert hello.wait(30), "no ClientHello"
        time.sleep(after_ms / 1000)
        waiting = call.is_alive()
        status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})
        assert status == 200, (status, doc)
        wait_until(lambda: "config: UserStored" in emu_log(unit)[mark:], timeout_s=60, what="the Off stored",
                   step_s=0.1)
        call.join(timeout=90)
    text = emu_log(unit)[mark:]
    stored = stored_after(text, began)
    user = [s for s in stores(text) if s["key"] == "User"]
    assert answer["error"] is None and answer["signatures"] == 3, answer
    return {"off_after_hello_host_ms": after_ms, "sent_during_the_connection": waiting,
            "off_stored_ms": stored - began, "connect_and_handshake_ms": answer["connect_ms"] + answer["handshake_ms"],
            "store_ms": user[0]["ms"] if user else None, "store_erases": user[0]["erases"] if user else None}


def _costs(unit) -> dict:
    figures = stats(unit)
    return {"rapi_gap_worst_ms": figures["rapi"]["gap_worst_ms"],
            "core0_lag_worst_us": figures["flash"]["core0_lag_worst_us"],
            "main_stack_high_water": main_stack_high_water(unit["emu_log"], after_ms=figures["uptime_ms"],
                                                           timeout_s=90),
            "heap_min_free": figures["heap"]["min_free"]}


def _check(figures: dict) -> None:
    assert figures["rapi_gap_worst_ms"] < RAPI_GAP_MS, figures
    assert figures["core0_lag_worst_us"] <= ONE_GO_US, figures
    assert figures["main_stack_high_water"] <= STACK_BOUND, figures


# --- a collecting store: a unit each --------------------------------------------------------------------------------

@pytest.mark.parametrize("layout", LAYOUTS)
def test_scenario_off_at_the_worst_moment(layout):
    """The Off is sent as the ClientHello arrives and its store collects; a power cut after it (EN low, then high)
    restarts in mode Off."""
    with _charger(layout, "worst") as unit:
        off = _off_during(unit, 0)
        figures = {**off, **_costs(unit)}
        _figures(f"{layout}, off with the ClientHello", figures)
        assert off["store_erases"] == 1, f"the Off's store did not collect: {figures}"
        assert off["off_stored_ms"] <= OFF_STORED_MS, figures
        _check(figures)
        mark = len(emu_log(unit))
        unit["power_cuts"] = 1
        assert _control(unit["emu_ctl"], "en low") == "ok" and _control(unit["emu_ctl"], "en high") == "ok"
        wait_until(lambda: "nova-esp32 " in emu_log(unit)[mark:] and try_state(unit), timeout_s=200,
                   what="the unit after the power cut")
        assert state(unit)["mode"] == "off", state(unit)


@pytest.mark.parametrize("after_ms", [150, 400])
@pytest.mark.parametrize("layout", LAYOUTS)
def test_scenario_off_during_a_handshake(layout, after_ms):
    with _charger(layout, f"off-{after_ms}") as unit:
        off = _off_during(unit, after_ms)
        figures = {**off, **_costs(unit)}
        _figures(f"{layout}, off {after_ms} ms after the ClientHello", figures)
        assert off["store_erases"] == 1, f"the Off's store did not collect: {figures}"
        assert off["off_stored_ms"] <= OFF_STORED_MS, figures
        _check(figures)


def test_scenario_a_store_goes_before_the_certificates():
    """An Off given at the start of an opening is stored before the three signatures are verified, and the connection
    opens. A store that does not come holds the opening for 2 s, in which the badge reader works, then it goes on."""
    with _charger("single", "before") as unit:
        hello, answer, opened = threading.Event(), threading.Event(), {}
        with tls_server(*fixture("server-p384"), hello=hello, answer=answer) as server:

            def off_at_the_start(then=lambda: None) -> int:
                """The Off is answered before the server says anything, and `then` is done while the unit has the
                server's answer. The guest's time once the connection is over."""
                hello.clear()
                answer.clear()
                call = threading.Thread(target=lambda: opened.update(connect(unit, server.port, authority=P384_ROOT)))
                call.start()
                assert hello.wait(30), "no ClientHello"
                assert api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})[0] == 200
                answer.set()
                then()
                call.join(timeout=90)
                assert opened["error"] is None and opened["signatures"] == 3, opened
                return stats(unit)["uptime_ms"]

            mark = len(emu_log(unit))
            over = off_at_the_start()
            stored = [s for s in stores(emu_log(unit)[mark:]) if s["key"] == "User"]
            # The signatures are the longest computation: a store that ended after them leaves less before the end.
            signatures_ms = stats(unit)["flash"]["core0_lag_worst_us"] / 1000
            figures = {"stored_before_the_end_ms": over - stored[0]["t1"] if stored else None,
                       "signatures_ms": signatures_ms, "handshake_ms": opened["handshake_ms"]}
            _figures("single, off before the server's answer", {**figures, **_costs(unit)})
            assert stored and stored[0]["erases"] == 1, stored
            assert over - stored[0]["t1"] > signatures_ms, figures

            mark = len(emu_log(unit))
            assert api(unit, "POST", "/api/v1/commands/mode", {"mode": "normal"})[0] == 200
            wait_until(lambda: "config: UserStored" in emu_log(unit)[mark:], timeout_s=60, what="the Normal stored")
            alone_ms = connect(unit, server.port, authority=P384_ROOT)["handshake_ms"]
            reader(unit)
            guest_sleep(unit, CLEAR_MS)
            seen = emu_log(unit).count(UNKNOWN_LINE)

            def badge() -> None:
                """The reader has its bus during the wait: it sees a badge before the 2 s are over."""
                reader(unit, UNKNOWN)
                wait_until(lambda: emu_log(unit).count(UNKNOWN_LINE) > seen, timeout_s=1.5, step_s=0.05,
                           what="a badge seen while the handshake waits")

            assert api(unit, "POST", "/debug/config-delay", {"ms": 5000})[0] == 200
            off_at_the_start(badge)
            assert api(unit, "POST", "/debug/config-delay", {"ms": 0})[0] == 200
            figures = {"alone_ms": alone_ms, "behind_a_store_that_does_not_come_ms": opened["handshake_ms"]}
            _figures("single, a store that does not come", figures)
            assert 1700 < opened["handshake_ms"] - alone_ms < 3000, figures
