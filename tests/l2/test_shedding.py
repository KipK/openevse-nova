"""L2: load shedding on the full chain of firmware/esp32 (change m2-load-shedding; task 4.4, group 5 extends this file),
on `test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the simulator, a vehicle charging
at 16 A on one phase) and a Mosquitto broker on the host (`mqtt_support.Broker`).

- 4.4 `test_scenario_settings_stored_applied_and_kept_over_a_restart`: the glue of the firmware. `PUT
  installer/shedding` is stored and applied without a restart (state: shedding state, cap, `installer.shedding_rev`), the
  sixth topic is subscribed, each needed input shows in the state, and after a restart the stored settings and the
  topics configured at boot act from the first state on (without the boot's `configured` bits the reason would be
  `no_source` and `inputs` empty).

L2 evidence only. Switched on as test_mqtt.py (NOVA_L2_MQTT=1). Logs in `artifacts/shedding/`.
"""
import os
import shutil
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing, try_state
from mqtt_support import TOPICS, Broker, nvs_args
from test_http import wait_until
from test_reset import BANNER, REBOOT_WAIT_S, RESTART, chain_unit

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

SHEDDING = "/api/v1/installer/shedding"
POWER = TOPICS["grid_power_topic"]
LIMIT = "nova/meter/power_limit"
SETTINGS = {"enabled": True, "power_limit_w": 6000, "current_limit_ma": None, "refresh_delay_s": 90,
            "fallback": "min", "rise_filter_s": 60}


def _shedding(unit) -> dict:
    status, doc = api(unit, "GET", SHEDDING, session=True)
    assert status == 200, (status, doc)
    return doc


def _put(unit, doc: dict, timeout_s: float = 120) -> dict:
    """Retried while the image is not yet marked valid (409 `image_not_confirmed`, about 31 s after a start)."""
    deadline = time.monotonic() + timeout_s
    while True:
        status, answer = api(unit, "PUT", SHEDDING, doc, session=True, timeout=30)
        if status == 409 and answer["error"]["code"] == "image_not_confirmed" and time.monotonic() < deadline:
            time.sleep(2)
            continue
        assert status == 200, (status, answer)
        return answer


def _wait(unit, pred, what: str, timeout_s: float = 30, publish=None) -> dict:
    """The first state document that satisfies `pred`; `publish()` runs before each look."""
    last: list = [None]

    def ready():
        if publish:
            publish()
        s = try_state(unit)
        if s:
            last[0] = (s["shedding"], s["limits"]["caps"]["load_shedding"])
        return s if s and pred(s) else None

    try:
        return wait_until(ready, timeout_s=timeout_s, what=what, step_s=2)
    except AssertionError as e:
        raise AssertionError(f"{e}; last shedding and cap seen: {last[0]}") from None


def test_scenario_settings_stored_applied_and_kept_over_a_restart():
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    workdir = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "shedding"
    workdir.mkdir(parents=True, exist_ok=True)
    with Broker() as broker:
        args, secrets = nvs_args(broker)
        with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), workdir / "chain", emu_timeout="1800s",
                        nvs_args=(*args, "--mqtt-topic", f"grid_power_limit={LIMIT}"), secrets=secrets or None) as unit:
            assert _shedding(unit)["enabled"] is False
            before = _wait(unit, lambda s: s["shedding"]["state"] == "off", "shedding off")
            assert before["limits"]["caps"]["load_shedding"] is None and before["shedding"]["inputs"] == {}, before

            assert _put(unit, SETTINGS) == SETTINGS
            s = _wait(unit, lambda s: s["shedding"]["state"] == "fallback", "the fallback before any reading", 10)
            assert s["installer"]["shedding_rev"] != before["installer"]["shedding_rev"], (before, s)
            assert s["limits"]["caps"]["load_shedding"] == 6000, s["limits"]
            assert set(s["shedding"]["inputs"]) == {"grid_power"}, s["shedding"]

            def live():
                broker.publish(LIMIT, "4000")
                broker.publish(POWER, "1000")

            s = _wait(unit, lambda s: s["shedding"]["state"] == "active" and s["shedding"]["power_limit_w"] == 4000,
                      "live power and dynamic limit", 60, publish=live)
            power = s["shedding"]["inputs"]["grid_power"]
            assert power["status"] == "live" and power["value_milli"] == 1_000_000 and power["age_ms"] < 15_000, power

            banners = emu_log(unit).count(BANNER)
            status, doc = api(unit, "POST", RESTART, {}, session=True)
            assert (status, doc) == (202, {}), (status, doc)
            wait_until(lambda: emu_log(unit).count(BANNER) > banners, timeout_s=REBOOT_WAIT_S + 150,
                       what="the chip to restart", step_s=0.5)
            s = _wait(unit, lambda s: True, "the unit to answer again", REBOOT_WAIT_S)
            assert s["shedding"]["state"] == "fallback" and s["shedding"]["reason"] == "waiting_readings", s["shedding"]
            assert set(s["shedding"]["inputs"]) == {"grid_power"}, s["shedding"]
            assert s["limits"]["caps"]["load_shedding"] == 6000, s["limits"]
            assert _shedding(unit) == SETTINGS
            _wait(unit, lambda s: s["shedding"]["state"] == "active", "live power after the restart", 90, publish=live)
