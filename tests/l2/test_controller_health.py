"""L2: what Nova says about the controller's protections (change m3-controller-health, task 2.3): a charging unit whose
controller goes hot, then cools down, and the fault counts of `info`.

Chain of `test_reset.chain_unit`, as `test_scenarios.py`. The heat is the relay's (`hot`, nova-rapi-relay README): a model
of the controller's thermal throttling read from its source, so nothing here says what a real hot controller does. The
controller maximum of the chain is 32 A and the unit asks for 16 A, so only a quarter (8 A) is below what Nova asks.
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1, esp32s3 only. Logs in `artifacts/controller_health/`.
"""
import os
from pathlib import Path

import pytest

from test_http import http_request, wait_until
from test_reset import CHARGE_WAIT_S, chain_unit
from test_scenarios import _wait_sim_capacity, _wait_state
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

# `$GP` is polled every 30 s: the hot temperature is read within one period, plus the time of the emulated chain.
TEMPERATURE_WAIT_S = 90


def test_scenario_hot_controller_reported_then_cooled(tmp_path_factory):
    """"Reduced to 12 A" (here 8 A) and "Current restored": the controller goes hot during a charge, the state gives
    `limits.temperature_ma` and the warning `temperature_limited` with `permitted_ma` unchanged; it cools, the controller
    goes back to its maximum, Nova lowers it to its own target again and both end. `info` has the fault counts."""
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "controller_health"
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), workdir) as unit:
        before = _wait_state(unit, lambda s: s["status"]["kind"] == "charging" and s["link"] == "up",
                             "the charge to start", CHARGE_WAIT_S)
        _wait_sim_capacity(unit, 16)
        assert before["limits"]["temperature_ma"] is None, before
        assert "temperature_limited" not in before["warnings"], before

        def fault_counts():
            status, _, info = http_request(unit["port"], "GET", "/api/v1/info")
            assert status == 200, (status, info)
            return info["controller"] and info["controller"]["health"]["fault_counts"]

        counts = wait_until(fault_counts, timeout_s=30, what="the fault counts in info")
        assert counts == {"gfci": 0, "ground": 0, "stuck_relay": 0}, counts

        assert _control(unit["relay_ctl"], "hot quarter") == "ok"
        hot = _wait_state(unit, lambda s: s["limits"]["temperature_ma"] is not None, "the thermal reduction",
                          TEMPERATURE_WAIT_S)
        assert hot["limits"]["temperature_ma"] == 8000, hot
        assert "temperature_limited" in hot["warnings"], hot
        assert hot["limits"]["permitted_ma"] == before["limits"]["permitted_ma"] == 16_000, hot
        _wait_sim_capacity(unit, 8)

        assert _control(unit["relay_ctl"], "hot off") == "ok"
        cool = _wait_state(unit, lambda s: s["limits"]["temperature_ma"] is None, "the end of the reduction",
                           TEMPERATURE_WAIT_S)
        assert "temperature_limited" not in cool["warnings"], cool
        assert cool["limits"]["permitted_ma"] == 16_000 and cool["status"]["kind"] == "charging", cool
        _wait_sim_capacity(unit, 16)
