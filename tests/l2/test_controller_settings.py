"""L2: the settings of the controller itself (changes m3-cable-current-detection task 3.3 and
m3-controller-installer-tools task 3.4, specs `controller-settings` and `rapi-link`).

One chain unit for the whole file, a 9.x controller (the relay's `version`), installer maximum 32 A; the tests run in
the order written and each starts where the one before left (vehicle unplugged, mode Normal, checks on). Every
scenario asserts the frames Nova wrote (the relay's log) with the answer. The restart of the controller is
test_controller_restart.py, the checks that fail at start test_controller_faults.py. L2 evidence only (esp-emu, the
simulator behind nova-rapi-relay, whose controller is a model). Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and
NOVA_L2_AUGMENT=1, esp32s3 only. Logs in `artifacts/controller_settings/`.
"""
import http.client
import json
import os
import time

import pytest

from controller_support import CONTROLLER, JSON, V9, Background, Unit, controller_unit, figures
from test_http import wait_until
from test_reset import _login
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

BEFORE_SYNC: dict = {}


def _before_link(port: int, host: str, relay_ctl: int) -> None:
    """The controller does not answer yet (`cut`, sent before the start): what the routes say then."""
    u = Unit({"port": port, "host": host, "auth": _login(port, host), "relay_ctl": relay_ctl})
    BEFORE_SYNC["get"] = u.call("GET", CONTROLLER)[:2]
    BEFORE_SYNC["put"] = u.put({"diode": False, "confirm": "diode"})[:2]
    BEFORE_SYNC["restart"] = u.restart()[:2]
    assert _control(relay_ctl, "cut 0") == "ok"


@pytest.fixture(scope="module")
def unit():
    with controller_unit("controller_settings", limit_ma=32_000, relay_setup=(*V9, "cut 600"),
                         before_link=_before_link) as u:
        u.wait_lock_released()
        yield u


def ok(answer) -> dict:
    status, code, doc = answer
    assert status == 200, (status, code, doc)
    return doc


def refused(answer, status: int, code: str) -> dict:
    assert answer[:2] == (status, code), answer
    return answer[2]


def written(u: Unit, body: dict, frames: list[str], resource: str = "") -> dict:
    """One setting written: 200 with the values read back, and exactly these frames."""
    start = u.mark()
    doc = ok(u.put(body, resource))
    assert u.writes(start) == frames, (body, u.writes(start))
    return doc


def not_written(u: Unit, body: dict, status: int, code: str, resource: str = "") -> dict:
    start = u.mark()
    error = refused(u.put(body, resource), status, code)
    assert u.writes(start) == [], (body, u.writes(start))
    return error


def next_after(u: Unit, start: int, body: str) -> str:
    frames = u.frames(start)
    return frames[frames.index(body) + 1]


def test_scenario_before_sync(unit):
    """A write before the first sync, or with the controller silent: 409, nothing sent."""
    print("before sync:", BEFORE_SYNC)
    assert BEFORE_SYNC["put"] == (409, "controller_state_unknown")
    assert BEFORE_SYNC["restart"] == (409, "link_not_ready")
    assert BEFORE_SYNC["get"][0] in (200, 503)


def test_scenario_get_after_sync(unit):
    status, code, doc = unit.call("POST", "/api/v1/commands/permanent-limit", {"limit_ma": 16_000}, auth=False)
    assert status == 200, (status, code, doc)
    settings = unit.get()
    assert settings["cable_detection"] == {"value": False, "changeable": True}
    assert settings["max_current_ma"] == {"value": 32_000, "changeable": True}
    assert settings["hardware_max_current_ma"] == {"value": 80_000, "changeable": True}
    assert settings["service_level"]["value"] == 2
    for check in ("diode", "vent", "ground", "stuck_relay", "gfi_self_test", "temperature", "boot_lock"):
        assert settings[check] == {"value": True, "changeable": True}, (check, settings[check])
    print("service level:", settings["service_level"], "over current:", settings["over_current"],
          "counters:", settings["fault_counters"])
    assert unit.get("/calibration")["current_calibration"]["value"] == {"scale": 220, "offset_ma": 0}
    assert unit.get("/display") == {"display_type": {"value": "colour", "changeable": True}}


def test_scenario_refused_with_a_vehicle(unit):
    wait_until(lambda: unit.state()["status"]["kind"] == "charging", timeout_s=120, what="the charge", step_s=0.5)
    not_written(unit, {"cable_detection": True}, 409, "vehicle_connected")
    start = unit.mark()
    status, code, _ = unit.put({"service_level": 1})
    print("service level while charging:", status, code)
    assert status == 409 and unit.writes(start) == []


def test_scenario_silent_controller(unit):
    """The controller off: 409 on a reading that is no longer one."""
    unit.unplug()
    unit.wait_controller("01")
    unit.relay("cut 14")
    wait_until(lambda: unit.state()["link"] != "up", timeout_s=12, what="the link down", step_s=0.3)
    not_written(unit, {"diode": False, "confirm": "diode"}, 409, "controller_state_unknown")
    refused(unit.restart(), 409, "link_not_ready")
    unit.settle()


def test_scenario_service_level(unit):
    """Refused in mode Normal, done in mode Off; the next frame is Nova's current."""
    unit.wait_controller("01")
    not_written(unit, {"service_level": 1}, 409, "controller_state_unknown")
    unit.mode("off")
    unit.wait_controller("fe")
    detected = unit.get()["service_level"]["detected"]
    start = unit.mark()
    doc = written(unit, {"service_level": 1}, ["SL 1"])
    assert doc["service_level"]["value"] == 1 and doc["service_level"]["detected"] is False, doc["service_level"]
    after = next_after(unit, start, "SL 1")
    assert after.startswith("SC ") and after.endswith(" V"), unit.frames(start)
    error = not_written(unit, {"max_current_ma": 32_000}, 422, "limit_out_of_range")
    assert (error["min_ma"], error["max_ma"]) == (6000, 24_000), error
    start = unit.mark()
    doc = written(unit, {"service_level": 2}, ["SL 2"])
    assert doc["service_level"]["value"] == 2
    assert next_after(unit, start, "SL 2").endswith(" V"), unit.frames(start)
    print(f"service level: detected before {detected}, after `$SL 1` and `$SL 2` the frames are "
          f"{[f for f in unit.frames(start)][:3]}")
    unit.mode("normal")
    unit.wait_controller("01")


def test_scenario_controller_maximum(unit):
    """24 then 32 A, one `$SC` each and Nova's current right after; the bounds; already set writes nothing."""
    unit.call("POST", "/debug/stats-reset")
    time.sleep(8)
    figures(unit, "idle, 8 s")
    unit.call("POST", "/debug/stats-reset")
    for amps in (24, 32):
        start = unit.mark()
        doc = written(unit, {"max_current_ma": amps * 1000}, [f"SC {amps}"])
        assert doc["max_current_ma"]["value"] == amps * 1000, doc["max_current_ma"]
        assert next_after(unit, start, f"SC {amps}") == "SC 16 V", unit.frames(start)
    wait_until(lambda: unit.state()["limits"]["permitted_ma"] == 16_000, timeout_s=10, what="16 A permitted",
               step_s=0.2)
    start = unit.mark()
    written(unit, {"max_current_ma": 32_000}, [])
    assert "GC" in unit.frames(start), "already set is judged on a new reading"
    for body in (40_000, 5_000):
        error = not_written(unit, {"max_current_ma": body}, 422, "limit_out_of_range")
        assert (error["min_ma"], error["max_ma"]) == (6000, 32_000), error
    error = not_written(unit, {"max_current_ma": 16_500}, 422, "invalid_field")
    assert error["field"] == "max_current_ma", error
    figures(unit, "after two $SC n and their resyncs")
    state = unit.relay_state()
    assert state["hb_trigger"] == "0" and state["hb_interval"] != "0", state


def test_scenario_hardware_maximum_once(unit):
    not_written(unit, {"hardware_max_current_ma": 40_000}, 422, "confirmation_required")
    for amps in (16_000, 80_000):
        error = not_written(unit, {"hardware_max_current_ma": amps, "confirm": "hardware_max_current_ma"}, 422,
                            "limit_out_of_range")
        assert (error["min_ma"], error["max_ma"]) == (32_000, 79_000), error
    doc = written(unit, {"hardware_max_current_ma": 40_000, "confirm": "hardware_max_current_ma"}, ["SC 40 M"])
    assert doc["hardware_max_current_ma"] == {"value": 40_000, "changeable": False}, doc["hardware_max_current_ma"]
    not_written(unit, {"hardware_max_current_ma": 50_000, "confirm": "hardware_max_current_ma"}, 409,
                "command_refused")


def test_scenario_checks(unit):
    """Ground check off with its warning, the self-test and the stuck relay check on again, the confirmations, and a
    value the last reading shows: a new reading says whether the controller still has it."""
    warned = lambda: "safety_check_disabled" in unit.state()["warnings"]  # noqa: E731
    for body in ({"ground": False}, {"ground": False, "confirm": "diode"}):
        not_written(unit, body, 422, "confirmation_required")
    doc = written(unit, {"ground": False, "confirm": "ground"}, ["FF G 0"])
    assert doc["ground"]["value"] is False
    wait_until(warned, timeout_s=10, what="the warning", step_s=0.2)
    written(unit, {"ground": True}, ["FF G 1"])
    wait_until(lambda: not warned(), timeout_s=10, what="the warning gone", step_s=0.2)
    written(unit, {"gfi_self_test": False, "confirm": "gfi_self_test"}, ["FF F 0"])
    time.sleep(1)
    assert not warned(), "no warning for the self-test"
    assert written(unit, {"gfi_self_test": True}, ["FF F 1"])["gfi_self_test"]["value"] is True
    written(unit, {"stuck_relay": False, "confirm": "stuck_relay"}, ["FF R 0"])
    assert written(unit, {"stuck_relay": True}, ["FF R 1"])["stuck_relay"]["value"] is True
    unit.relay("menu diode off")  # Nova's last reading still says on: judged on a new one, so written
    start = unit.mark()
    written(unit, {"diode": True}, ["FF D 1"])
    assert unit.frames(start).index("GE") < unit.frames(start).index("FF D 1"), unit.frames(start)
    start = unit.mark()
    written(unit, {"diode": True}, [])
    assert "GE" in unit.frames(start), "already set is said on a new reading only"


def test_scenario_cable_detection(unit):
    """On and off, a lost reply, a lost write, a client that waits on a slow link, a controller without the command."""
    assert written(unit, {"cable_detection": True}, ["FF P 1"])["cable_detection"]["value"] is True
    not_written(unit, {"cable_detection": False}, 422, "confirmation_required")
    not_written(unit, {"cable_detection": False, "confirm": "diode"}, 422, "confirmation_required")
    written(unit, {"cable_detection": True}, [])

    unit.relay("drop-write")  # applied, its reply lost: the reading back says it was done
    start = unit.mark()
    began = time.monotonic()
    doc = ok(unit.put({"cable_detection": False, "confirm": "cable_detection"}))
    print(f"reply lost: 200 after {time.monotonic() - began:.1f} s")
    assert doc["cable_detection"]["value"] is False and unit.writes(start) == ["FF P 0"]

    # A write lost: the relay applies it and keeps the reply, and the controller's menu undoes it before the reading.
    unit.relay("drop-write")
    start = unit.mark()
    lost = Background(lambda: unit.put({"diode": False, "confirm": "diode"}, timeout=20))
    unit.wait_frame(start, "FF D 0")
    unit.relay("menu diode on")
    answer = lost.join()
    refused(answer, 504, "outcome_unknown")
    print(f"write lost: 504 after {lost.elapsed:.1f} s")
    assert lost.elapsed < 12
    after = unit.mark()
    wait_until(lambda: unit.frames(after).count("GS") >= 3, timeout_s=20, what="three more polls", step_s=0.3)
    assert unit.writes(start) == ["FF D 0"], "a write is never sent again"

    written(unit, {"cable_detection": True}, ["FF P 1"])
    unit.relay("pp-build off")
    start = unit.mark()
    refused(unit.put({"cable_detection": False, "confirm": "cable_detection"}), 409, "command_refused")
    assert unit.writes(start) == ["FF P 0"], unit.writes(start)
    unit.relay("pp-build on")


def test_scenario_cable_ratings(unit):
    """A 20 A cable limits the current, a cable without a rating is a fault; both refuse the change while plugged."""
    status, code, doc = unit.call("POST", "/api/v1/commands/permanent-limit", {"limit_ma": 32_000}, auth=False)
    assert status == 200, (status, code, doc)
    ok(unit.put({"cable_detection": True}))
    unit.relay("cable 20")
    unit.plug()
    limits = wait_until(lambda: (lambda l: l if l["binding"] == "cable" else None)(unit.state()["limits"]),
                        timeout_s=60, what="the cable binding", step_s=0.3)
    assert limits["permitted_ma"] == 20_000, limits
    not_written(unit, {"cable_detection": False, "confirm": "cable_detection"}, 409, "vehicle_connected")
    unit.unplug()
    unit.wait_controller("01")
    unit.relay("cable none")
    unit.plug()
    unit.wait_controller("10")
    start = unit.mark()
    status, code, _ = unit.put({"cable_detection": False, "confirm": "cable_detection"})
    print("off with a cable without rating:", status, code)
    assert status == 409 and unit.writes(start) == []
    assert not [f for f in unit.frames(start) if f.startswith(("FD", "FE", "FR"))], "no command clears it"
    unit.unplug()
    unit.wait_controller("01")
    unit.relay("cable 32")
    written(unit, {"cable_detection": False, "confirm": "cable_detection"}, ["FF P 0"])
    status, code, doc = unit.call("POST", "/api/v1/commands/permanent-limit", {"limit_ma": 16_000}, auth=False)
    assert status == 200, (status, code, doc)


def test_scenario_calibration_display_counters(unit):
    calibration = lambda s, o: {"current_calibration": {"scale": s, "offset_ma": o}}  # noqa: E731
    value = lambda d: d["current_calibration"]["value"]  # noqa: E731
    unit.unplug()
    unit.wait_controller("01")
    for scale, offset in ((214, 0), (37, -135)):
        doc = written(unit, calibration(scale, offset), [f"SA {scale} {offset}"], "/calibration")
        assert value(doc) == {"scale": scale, "offset_ma": offset}
    not_written(unit, calibration(40_000, 0), 422, "invalid_field", "/calibration")
    not_written(unit, {"diode": True}, 400, "invalid_body", "/calibration")
    not_written(unit, {"display_type": "monochrome"}, 400, "invalid_body")
    unit.relay("drop-write")
    assert value(written(unit, calibration(214, 0), ["SA 214 0"], "/calibration")) == {"scale": 214, "offset_ma": 0}

    unit.relay("sa-build unsigned")  # an older build reads -135 as -2865: not done
    start = unit.mark()
    status, code, _ = unit.put(calibration(37, -135), "/calibration")
    print("calibration on a build without signs:", status, code)
    assert status in (409, 504) and unit.writes(start) == ["SA 37 -135"], (status, code, unit.writes(start))
    wait_until(lambda: value(unit.get("/calibration")) == {"scale": 37, "offset_ma": -2865}, timeout_s=10,
               what="the value the controller kept", step_s=0.3)
    unit.relay("sa-build signed")
    written(unit, calibration(220, 0), ["SA 220 0"], "/calibration")

    assert written(unit, {"display_type": "monochrome"}, ["S0 0"], "/display")["display_type"]["value"] == \
        "monochrome"
    assert written(unit, {"display_type": "colour"}, ["S0 1"], "/display")["display_type"]["value"] == "colour"
    unit.relay("rgb-build off")
    start = unit.mark()
    refused(unit.put({"display_type": "colour"}, "/display"), 409, "command_refused")
    assert unit.writes(start) == ["S0 1"], unit.writes(start)
    unit.relay("rgb-build on")

    unit.relay("faults 0 14 0")
    not_written(unit, {"fault_counters": 0}, 422, "confirmation_required")
    reset = {"fault_counters": 0, "confirm": "fault_counters"}
    start = unit.mark()
    doc = written(unit, reset, ["FC"])
    assert doc["fault_counters"]["value"] == {"gfci": 0, "ground": 0, "stuck_relay": 0}, doc["fault_counters"]
    assert unit.frames(start).index("GF") < unit.frames(start).index("FC"), "judged on a new reading"
    unit.relay("fc-build off")
    unit.relay("faults 1 0 0")
    start = unit.mark()
    refused(unit.put(reset), 409, "command_refused")
    assert unit.writes(start) == ["FC"], unit.writes(start)
    unit.relay("fc-build on")
    unit.relay("faults 0 0 0")


def test_scenario_stalled_core_and_low_heap(unit):
    """Core 1 stalled for longer than the command may wait, then a heap too low for the answer: 503, nothing sent."""
    body = {"diode": False, "confirm": "diode"}
    assert unit.get()["diode"]["value"] is True
    start = unit.mark()
    status, code, doc = unit.call("POST", "/debug/stall", {"ms": 5000})
    assert status == 200, (status, code, doc)
    time.sleep(0.3)  # the stall begins after core 1's next turn
    began = time.monotonic()
    refused(unit.put(body), 503, "busy")
    print(f"stalled core 1: 503 after {time.monotonic() - began:.1f} s")
    after = unit.mark()
    wait_until(lambda: unit.frames(after).count("GS") >= 3, timeout_s=20, what="three polls", step_s=0.3)
    assert unit.writes(start) == [], "sent after the 503"
    assert unit.get()["diode"]["value"] is True

    # At low heap a new connection is reset (its task finds no room): the write goes on one opened before.
    start = unit.mark()
    conn = http.client.HTTPConnection("127.0.0.1", unit.port, timeout=30)

    def send(method: str, path: str, body: dict | None = None):
        conn.request(method, path, body=None if body is None else json.dumps(body).encode(),
                     headers={"Host": unit.host, **JSON, **unit.auth})
        answer = conn.getresponse()
        return answer.status, json.loads(answer.read() or b"null")

    assert send("GET", "/api/v1/info")[0] == 200
    status, doc = send("POST", "/debug/heap-leave", {"bytes": 16_384})
    assert status == 200, (status, doc)
    try:
        print("low heap:", doc)
        status, doc = send("PUT", CONTROLLER, body)
        assert (status, doc["error"]["code"]) == (503, "busy"), (status, doc)
    finally:
        assert send("POST", "/debug/heap-leave", {"bytes": 0})[0] == 200
        conn.close()
    after = unit.mark()
    wait_until(lambda: unit.frames(after).count("GS") >= 3, timeout_s=20, what="three polls", step_s=0.3)
    assert unit.writes(start) == []


def test_scenario_figures(unit):
    figures(unit, "end of the settings file")
    assert unit.relay_state()["hb_trigger"] == "0"
