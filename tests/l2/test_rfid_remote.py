"""L2: the two remote start policies over HTTP and MQTT (change `m4-rfid`, task 4.1; specs `rfid-access` "Only an
explicit remote Resume may substitute for a badge", `mqtt` "The charge enabled state"), with a Mosquitto broker on the
host and the unit accepting commands. A unit of its own per test.

L2 evidence only. Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1, NOVA_L2_MQTT=1 and docker, esp32s3 only.
"""
import contextlib
import json
import os
import shutil

import pytest

from console_support import pytest_missing, relay_len, state
from mqtt_support import BASE, Broker, nvs_args, status_of
from rfid_support import (ACCESS, BADGE_A, MIN_OFF_MS, access, assert_no_identity, assert_nothing_starts,
                          assert_refused_by_the_gate, cmds, guest_sleep, installer, kind, resume, rfid_unit, stop,
                          wait_access, wait_cmd, wait_stopped, wait_vehicle_seen)
from test_http import wait_until
from test_reset import CHARGE_WAIT_S

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

ENABLE = f"{BASE}/set/charge_enabled"
ENABLED = f"{BASE}/charge_enabled"
REFUSED = f"{BASE}/command_refused"


@contextlib.contextmanager
def _unit(name: str, access_record: str, before=None):
    """A unit that accepts commands, connected to a broker of its own; `before(broker)` runs before it boots."""
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    with Broker(config_extra="log_type subscribe") as broker, broker.subscribe(f"{BASE}/#") as sub:
        if before:
            before(broker)
        args, _ = nvs_args(broker)
        with rfid_unit(name, access_record, nvs_args=(*args, "--mqtt-accept-commands")) as unit:
            unit.update(broker=broker, sub=sub)
            wait_until(lambda: broker.log_lines(f" {BASE}/set/+"), timeout_s=90, what="the command subscription",
                       step_s=0.3)
            yield unit


def _published(unit, payload: str, mark: int = 0, timeout_s: float = 30) -> None:
    unit["sub"].wait(ENABLED, payload, mark=mark, timeout_s=timeout_s)


def test_scenario_remote_start_off_refuses_every_network_start(request):
    """An `ON` kept by the broker, a live `ON` and an HTTP Resume all start nothing: the switch reads `OFF` and the
    refusal names the gate. No identity on any topic."""
    def retained(broker):
        broker.publish(ENABLE, "ON", retain=True)

    with _unit(request.node.name, "required", retained) as unit:
        _published(unit, "OFF", timeout_s=60)
        wait_until(lambda: status_of(unit)["dropped"]["retained"] >= 1, timeout_s=30, what="the retained ON dropped")
        assert_nothing_starts(unit, 0, MIN_OFF_MS)
        # The vehicle is seen: only the policy is left to refuse.
        wait_vehicle_seen(unit)

        start, mark = relay_len(unit), unit["sub"].mark()
        unit["broker"].publish(ENABLE, "ON")
        refused = wait_until(lambda: unit["sub"].since(mark, REFUSED), timeout_s=20, what="the refusal", step_s=0.3)
        doc = json.loads(refused[0].payload)
        assert (doc["reason"], doc["gates"]) == ("gate_closed", ["rfid"]), doc
        assert_refused_by_the_gate(unit)
        assert "FE" not in cmds(unit, start)
        assert "rfid" in state(unit)["closed_gates"] and state(unit)["remote_start"] is False
        assert_no_identity("\n".join(f"{m.topic} {m.payload}" for m in unit["sub"].since(0, None)))


def test_scenario_remote_start_on_from_mqtt_and_http(request):
    """With remote start on, a live `ON` grants and charges, the retained one does not; any known badge stops it; an
    HTTP Resume grants again; turning remote start off ends that permission. No identity on any topic."""
    def retained(broker):
        broker.publish(ENABLE, "ON", retain=True)

    with _unit(request.node.name, "remote", retained) as unit:
        wait_until(lambda: status_of(unit)["dropped"]["retained"] >= 1, timeout_s=30, what="the retained ON dropped")
        assert_nothing_starts(unit, 0, MIN_OFF_MS)
        assert state(unit)["remote_start"] is True
        wait_vehicle_seen(unit)

        start, mark = relay_len(unit), unit["sub"].mark()
        unit["broker"].publish(ENABLE, "ON")
        wait_cmd(unit, start, "FE")
        wait_until(lambda: kind(unit) == "charging", timeout_s=CHARGE_WAIT_S, what="charging", step_s=0.5)
        assert access(unit) == "granted"
        _published(unit, "ON", mark)

        mark = unit["sub"].mark()
        stop(unit, BADGE_A)  # a remote permission: any known badge ends it
        _published(unit, "OFF", mark)

        guest_sleep(unit, MIN_OFF_MS)
        start = relay_len(unit)
        status, doc = resume(unit)
        assert status == 200, (status, doc)
        wait_cmd(unit, start, "FE")
        wait_access(unit, "granted")
        wait_until(lambda: kind(unit) == "charging", timeout_s=CHARGE_WAIT_S, what="charging", step_s=0.5)

        start = relay_len(unit)
        status, doc = installer(unit, "PUT", ACCESS, {"required": True, "remote_start": False})
        assert status == 200, (status, doc)
        wait_stopped(unit, start)
        assert_no_identity("\n".join(f"{m.topic} {m.payload}" for m in unit["sub"].since(0, None)))
