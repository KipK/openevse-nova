"""L2: an Off behind a collecting store with seven keys and MQTT's heap (change m2-mqtt-client task 6.9; design A12, R6,
safety review 0.7 F4; spec `energy-meter` "Off during a meter save", m1-config D6 "Off stored within 1000 ms").

The reruns of test_energy_meter.py `test_off_behind_a_collecting_energy_store` and test_flash_churn.py
`test_off_behind_a_collecting_installer_store[six-keys]` on a unit that also holds an MQTT record (the seventh key)
and runs a session: `test_reset.chain_unit` (a vehicle charging at 16 A) whose map holds the installer, user, system,
credentials, provisioning, energy and MQTT records and is aged (`nova-nvs --aged-for-energy`, or
`--aged-for-installer-ma 20000 --with-energy`) so that the next energy (or installer) store collects garbage and so
copies the MQTT record. While MQTT is connected to a Mosquitto broker on the host with one message per second on each
of the five measurement topics, and 2 (or 3) event streams are open and read, the store is started (an installer
meter reset, or an installer PUT of 20 A) and an Off is sent as soon as the console shows it begun. Asserted: the
store collected (one erase), MQTT stayed connected, no stream was cut, and the Off was stored at most 1000 ms after
the store began, with 2 streams and with 3 (A12, R6: the 3-stream case was to be recorded and left to the owner if it
failed; it measured 568 ms on 2026-12-20, so it is held to the same bound, and a failure there goes to the owner).
`/debug/stats` `flash.cache_heap_free_worst` and the rest go to `figures.txt`.

The MQTT record: every field at its bound but the host, client id 23 B, user 32 B, password 64 B, base topic 32 B,
five 52 B topics: 440 B with the 6-byte envelope. The largest record, 496 B, needs a 64-byte host name, and esp-emu's
DNS forwarder relays only to the host's resolvers, so no name can be made to resolve to the broker (tests/l2/README.md,
SNTP): the host is the gateway's IPv4 literal, 56 B short of the largest.

L2 only (emulated flash timing, cores and network). Switched on by NOVA_L2_HTTP, NOVA_L2_CONTROL and NOVA_L2_MQTT,
esp32s3 only. Logs in `artifacts/mqtt-off-store/`.
"""
import json
import os
import shutil
import threading
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing, stats, wait_kind
from mqtt_support import (STACK_BOUND, Broker, Feeder, main_stack_high_water, nvs_args, readings_of, status_of,
                          wait_state)
from test_flash_churn import OFF_STORED_BOUND_MS, USER_STORED, off_latencies, stored_after, stores
from test_http import STATION, wait_until
from test_reset import CHARGE_WAIT_S, chain_unit
from ws_client import Closed, WsClient

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

RESET = "/api/v1/installer/energy/reset"
LIMITS = "/api/v1/installer/limits"
USER, PASSWORD = "u" * 32, "P" * 63 + "w"
CLIENT_ID = "nova-l2-" + "c" * 15
BASE = "nova/l2/" + "b" * 24
TOPICS = {k: f"nova/meter/{k[:-6]}/".ljust(52, "t") for k in (
    "grid_power_topic", "grid_current_l1_topic", "grid_current_l2_topic", "grid_current_l3_topic", "grid_voltage_topic")}
SETTLE_S = 6


def _image() -> Path:
    return Path(os.environ.get("NOVA_L2_IMAGE", ""))


def _artifacts(name: str = "") -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt-off-store" / name


def _figures(name: str, figures: dict) -> None:
    line = f"6.9 {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    _artifacts().mkdir(parents=True, exist_ok=True)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


class _Stream:
    """An event stream read by a thread, so the unit never stalls on a full window and cuts it as a slow peer."""

    def __init__(self, port: int):
        self.client = WsClient.connect(port, host=STATION, timeout=15)
        assert self.client.recv_json(timeout=10)["type"] == "state"
        self.frames, self.ended = 0, None
        self.thread = threading.Thread(target=self._read, daemon=True)
        self.thread.start()

    def _read(self) -> None:
        while True:
            try:
                self.client.recv_frame(timeout=60)
                self.frames += 1
            except (Closed, OSError) as e:
                self.ended = repr(e)
                return

    def close(self) -> None:
        self.client.close()
        self.thread.join(timeout=5)


class _Ticks:
    """One message per second on each topic (`mqtt_support.Feeder`), from a thread."""

    def __init__(self, broker: Broker):
        self.feeder = Feeder(broker, list(TOPICS.values()))
        self.halt = threading.Event()
        self.thread = threading.Thread(target=self._run, daemon=True)
        self.thread.start()

    def _run(self) -> None:
        while not self.halt.wait(1.0):
            self.feeder.tick()

    def stop(self) -> int:
        self.halt.set()
        self.thread.join(timeout=5)
        self.feeder.close()
        return self.feeder.sent


@pytest.mark.parametrize("streams", [2, 3])
@pytest.mark.parametrize("store", ["energy", "installer"])
def test_off_behind_a_collecting_store_with_mqtt(store, streams):
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    key = {"energy": "Energy", "installer": "Installer"}[store]
    aged = ("--aged-for-energy",) if store == "energy" else ("--aged-for-installer-ma", "20000", "--with-energy")
    with Broker(auth=True, user=USER, password=PASSWORD) as broker:
        args, secrets = nvs_args(broker, client_id=CLIENT_ID, base=BASE, topics=TOPICS)
        with chain_unit(_image(), _artifacts(f"{store}-{streams}-streams"), emu_timeout="1200s",
                        nvs_args=(*aged, *args), secrets={"ap_psk": "aged-ap-psk-1", **secrets}) as unit:
            wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
            wait_state(unit, "connected", 90)
            ticks = _Ticks(broker)
            opened: list[_Stream] = []
            try:
                for _ in range(streams):
                    opened.append(_Stream(unit["port"]))
                time.sleep(SETTLE_S)
                wait_until(lambda: readings_of(unit)["grid_power"], timeout_s=15, what="a reading")
                time.sleep(SETTLE_S)
                assert api(unit, "POST", "/debug/stats-reset", {})[0] == 200
                heap_before = stats(unit)["heap"]
                started = len(emu_log(unit))
                answered: list = []

                def begin() -> None:
                    while True:  # a 409 `image_not_confirmed` (the mark not stored yet) starts no store: again
                        if store == "energy":
                            status, doc = api(unit, "POST", RESET, {"confirm": "energy-reset"}, session=True, timeout=60)
                        else:
                            status, doc = api(unit, "PUT", LIMITS, {"max_current_ma": 20000, "phases": 1}, session=True,
                                              timeout=60)
                        if not (status == 409 and doc["error"]["code"] == "image_not_confirmed"):
                            answered.append((status, doc))
                            return
                        time.sleep(1)

                thread = threading.Thread(target=begin)
                thread.start()
                wait_until(lambda: f"config: store {key} begins" in emu_log(unit)[started:], timeout_s=120,
                           what=f"the {store} store", step_s=0.02)
                before_off = stats(unit)["uptime_ms"]
                status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})
                assert status == 200, (status, doc)
                thread.join(timeout=60)
                wait_until(lambda: USER_STORED.search(emu_log(unit)[started:]), timeout_s=30, what="the Off stored",
                           step_s=0.2)
                text = emu_log(unit)[started:]
                after = stats(unit)
                mqtt = status_of(unit)
                ended = [s.ended for s in opened if s.ended]
            finally:
                sent = ticks.stop()
                for s in opened:
                    s.close()
            top = main_stack_high_water(unit["emu_log"], after_ms=stats(unit)["uptime_ms"])
    done = [s for s in stores(text) if s["key"] == key]
    assert answered and 200 <= answered[0][0] < 300, answered
    assert done and done[0]["ok"] and done[0]["erases"] == 1, f"the {store} store did not collect: the aged image missed ({done})"
    stored_at = stored_after(text, done[0]["t0"])
    assert stored_at is not None, "the Off was not stored"
    flash = after["flash"]
    figures = {"store": done[0], "streams": streams, "off_stored_ms_after_the_store_began": stored_at - done[0]["t0"],
               "off_stored_ms_after_the_request": stored_at - before_off, "off_seen_in_snapshot": off_latencies(text),
               "cache_heap_free_worst": flash["cache_heap_free_worst"], "cache_hot_reserve": flash["cache_hot_reserve"],
               "store_worst": flash["store_worst"], "core0_lag_worst_us": flash["core0_lag_worst_us"],
               "heap_before": heap_before, "heap_min_free": after["heap"]["min_free"], "mqtt_state": mqtt["state"],
               "messages_per_topic": sent, "streams_ended": ended, "main_stack_high_water": top}
    _figures(f"off behind a collecting {store} store, MQTT, {streams} streams", figures)
    assert stored_at >= done[0]["t1"], f"the Off was stored inside the {store} store: {figures}"
    assert mqtt["state"] == "connected" and not ended, figures
    assert top <= STACK_BOUND, f"main stack high-water {top} B"
    assert figures["off_stored_ms_after_the_store_began"] <= OFF_STORED_BOUND_MS, figures
