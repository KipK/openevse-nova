"""L2: the status LEDs on the full chain (change m4-status-led, task 1.6; spec `status-led`, design D3, D4, D8), on
`test_reset.chain_unit` (esp-emu with the `test` image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator).

An emulator image has no LED driver (design D8): what is read is its log line at each change of colour, effect or
brightness, never at a blink, and the three lines of the start test. Times are the guest's, from the log's own
milliseconds. One unit; the tests run in the order written and each starts where the one before ended.

L2 evidence only: no LED, no RMT, an emulated chip and a simulated controller. The light itself is L3 (task 3.1).
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1 (ci-run.sh sets all three for `nova`), esp32s3 only.
Logs and `figures.txt` in `artifacts/led/`.
"""
import json
import os
import re
import urllib.request
from pathlib import Path

import pytest

from console_support import api, emu_log, sim, stats, wait_kind
from test_energy_meter import _first_state_after_boot
from test_http import wait_until
from test_reset import BANNER, CHARGE_WAIT_S, RESTART, chain_unit
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

LED = "/api/v1/installer/led"
LED_LINE = re.compile(r"^\s*(\d+) INFO\s+\S*status_led: led: (.*?)\s*$", re.M)
STATE_LINE = re.compile(r"colour=(\w+) effect=(\w+) brightness=(\d+)")
# The first frame in which the controller says it charges: a `$GS` reply or its own notice.
CHARGING_RX = re.compile(r"^\s*\d+ INFO\s+rapi: (\d+) RX \$(?:OK 03|AT 03|ST 03)\b", re.M)
PRESS_RX = re.compile(r"^\s*\d+ INFO\s+rapi: (\d+) RX \$AN 0\b", re.M)
LINK_NOT_UP = re.compile(r"^\s*(\d+) INFO\s+\S+: charger: event \d+ Link\((?!Up)", re.M)
GUEST_MS = re.compile(r"^\s*(\d+) (?:INFO|WARN|ERROR)", re.M)
# The spec's bound from a new state to the light.
SHOWN_MS = 1_000
# The task looks every 250 ms: a rest of 10 s is logged that long after the last change, plus a few ticks at most.
REST_S = 10
REST_MS = (REST_S * 1_000, REST_S * 1_000 + 1_000)
NORMAL, REST = 40, 5


def _artifacts(name: str = "") -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "led" / name


@pytest.fixture(scope="module")
def unit():
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts("chain"), emu_timeout="1200s") as raw:
        yield raw


def _lines(unit, since: int = 0) -> list[tuple[int, str]]:
    """(guest ms, text) of every LED line after the console offset `since`."""
    return [(int(ms), text) for ms, text in LED_LINE.findall(emu_log(unit)[since:])]


def _states(unit, since: int = 0) -> list[tuple[int, str, str, int]]:
    """(guest ms, colour, effect, brightness) of every change after `since`."""
    found = ((ms, STATE_LINE.fullmatch(text)) for ms, text in _lines(unit, since))
    return [(ms, m.group(1), m.group(2), int(m.group(3))) for ms, m in found if m]


def _next(unit, since: int, colour: str | None = None, brightness: int | None = None, timeout_s: float = 40):
    """The first change after `since` with this colour and this brightness."""
    def found():
        return next((s for s in _states(unit, since)
                     if colour in (None, s[1]) and brightness in (None, s[3])), None)

    return wait_until(found, timeout_s=timeout_s, what=f"LEDs {colour} at {brightness} %", step_s=0.3)


def _match_ms(unit, pattern: re.Pattern, since: int, what: str, timeout_s: float = 40) -> int:
    def found():
        return pattern.search(emu_log(unit)[since:])

    return int(wait_until(found, timeout_s=timeout_s, what=what, step_s=0.3).group(1))


def _guest_past(unit, ms: int) -> None:
    """Wait until the console shows a line written after the guest's time `ms`."""
    wait_until(lambda: max(int(t) for t in GUEST_MS.findall(emu_log(unit)[-4000:])) >= ms, timeout_s=90,
               what=f"the guest past {ms} ms", step_s=0.5)


def _rests(unit, since: int, after_ms: int, colour: str) -> int:
    """The LEDs go to rest, `colour` unchanged, REST_S after `after_ms`. Returns the guest ms of the rest."""
    ms, shown, _, _ = _next(unit, since, brightness=REST)
    assert shown == colour and REST_MS[0] <= ms - after_ms <= REST_MS[1], (shown, ms - after_ms, _states(unit, since))
    return ms


def _put(unit, brightness: int, rest: int = REST, delay_s: int = REST_S) -> dict:
    body = {"brightness_pct": brightness, "rest_brightness_pct": rest, "rest_delay_s": delay_s}
    answer = api(unit, "PUT", LED, body, session=True, timeout=30)
    assert answer == (200, body), answer
    return body


def _error(unit, path: str, body: dict | None = None) -> None:
    req = urllib.request.Request(f"http://127.0.0.1:{unit['sim_http']}/api/errors/{path}", method="POST",
                                 data=json.dumps(body or {}).encode(), headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=10) as r:
        assert r.status == 200, r.status


def _figures(unit, what: str) -> None:
    read = stats(unit)
    stack = read["stack"]
    line = json.dumps({"led": what, "main_stack_free": stack["main_total"] - stack["main_used"], "stack": stack,
                       "heap_free": read["heap"]["free"], "heap_lowest": read["heap"]["min_free"]})
    print(line)
    with _artifacts("figures.txt").open("a") as f:
        f.write(line + "\n")


def test_scenario_start_test_then_the_state(unit):
    """"The LEDs start from a known state": red, green and blue at the normal brightness, the state shown within
    1500 ms of the first of them, then the charge. White only if the status is still unknown then: the link may be up
    before the test ends (white is seen on the link cut)."""
    _, colour, effect, brightness = _next(unit, 0, colour="Teal")
    assert (effect, brightness) == ("Steady", NORMAL), (effect, brightness)
    lines = _lines(unit)
    assert [text for _, text in lines[:3]] == [
        f"test rgb=[{rgb}] brightness={NORMAL}" for rgb in ("255, 0, 0", "0, 255, 0", "0, 0, 255")], lines[:4]
    states = _states(unit)
    assert lines[3][0] == states[0][0], lines[:5]
    took = states[0][0] - lines[0][0]
    up = _match_ms(unit, re.compile(r"^\s*(\d+) INFO\s+\S+: charger: event \d+ Link\(Up\)", re.M), 0, "the link up")
    print(f"state shown {took} ms after the start of the test, link up at {up} ms, first state {states[0]}")
    assert took <= 1_500, took
    assert all(c == "White" for ms, c, _, _ in states if ms < up), (up, states)


def test_scenario_charge_starts(unit):
    """"Charge starts": green without a vehicle, yellow once connected, teal within 1000 ms of the first frame in which
    the controller says that it charges."""
    offset = len(emu_log(unit))
    sim(unit, "/api/ev/disconnect")
    _next(unit, offset, colour="Green")
    offset = len(emu_log(unit))
    sim(unit, "/api/ev/connect")
    _next(unit, offset, colour="Yellow")
    offset = len(emu_log(unit))
    sim(unit, "/api/ev/request_charge")
    teal = _next(unit, offset, colour="Teal")
    charging = _match_ms(unit, CHARGING_RX, offset, "the controller charging")
    print(f"teal {teal[0] - charging} ms after the controller reports the charge")
    assert 0 <= teal[0] - charging <= SHOWN_MS, (teal, charging)
    assert [c for _, c, _, _ in _states(unit, offset)] == ["Teal"], _states(unit, offset)


def test_scenario_link_lost_gives_white(unit):
    """"Controller link lost": white within 1000 ms, and nothing else while the link is down, never the last state."""
    offset = len(emu_log(unit))
    assert _control(unit["relay_ctl"], "cut 600") == "ok"
    down = _match_ms(unit, LINK_NOT_UP, offset, "the link down", 60)
    white = _next(unit, offset, colour="White")
    print(f"white {white[0] - down} ms after the link stops being up")
    assert white[0] - down <= SHOWN_MS, (white, down)
    _guest_past(unit, white[0] + 8_000)
    assert [c for _, c, _, _ in _states(unit, offset)] == ["White"], _states(unit, offset)
    offset = len(emu_log(unit))
    assert _control(unit["relay_ctl"], "cut 0") == "ok"
    _next(unit, offset, colour="Teal", timeout_s=90)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the cut")


def test_scenario_rest_after_the_delay_and_a_press_wakes(unit):
    """"The LEDs rest when nothing changes" and "Press while resting": settings applied without a restart, rest 10 s
    after the last change of colour, and a press that changes no state (no vehicle) wakes the light for the delay."""
    _put(unit, NORMAL)
    offset = len(emu_log(unit))
    sim(unit, "/api/ev/disconnect")
    green = _next(unit, offset, colour="Green")
    assert green[3] == NORMAL, green
    _rests(unit, offset, green[0], "Green")

    offset = len(emu_log(unit))
    assert _control(unit["relay_ctl"], "inject esp $AN 0") == "ok"
    pressed = _match_ms(unit, PRESS_RX, offset, "the press")
    woken = _next(unit, offset, brightness=NORMAL)
    print(f"awake {woken[0] - pressed} ms after the press")
    assert woken[1] == "Green" and 0 <= woken[0] - pressed <= SHOWN_MS, (woken, pressed)
    _rests(unit, offset, woken[0], "Green")
    assert [c for _, c, _, _ in _states(unit, offset)] == ["Green", "Green"], _states(unit, offset)


def test_scenario_fault_is_red_and_stays(unit):
    """"A fault stays visible": from rest, steady red at the normal brightness, past the rest delay; the delay starts
    again when the fault ends. With the brightness 0 %, red at 10 % ("Brightness 0 and a fault")."""
    offset = len(emu_log(unit))
    for path in ("/api/ev/connect", "/api/ev/request_charge"):
        sim(unit, path)
    teal = _next(unit, offset, colour="Teal")
    _rests(unit, offset, teal[0], "Teal")
    for normal, shown in ((NORMAL, NORMAL), (0, 10)):
        if normal != NORMAL:
            offset = len(emu_log(unit))
            _put(unit, normal)
            _next(unit, offset, brightness=0)
        offset = len(emu_log(unit))
        _error(unit, "trigger", {"error": "gfci"})
        red = _next(unit, offset, colour="Red")
        assert red[2:] == ("Steady", shown), red
        _guest_past(unit, red[0] + REST_MS[1] + 2_000)
        assert _states(unit, offset) == [red], _states(unit, offset)
        offset = len(emu_log(unit))
        _error(unit, "clear")
        wait_until(lambda: any(s[1] != "Red" for s in _states(unit, offset)), timeout_s=40, what="the fault gone",
                   step_s=0.3)
        ended = _states(unit, offset)[0]
        assert ended[3] == normal, ended
        if normal == NORMAL:
            ms, _, _, _ = _next(unit, offset, brightness=REST)
            # The colour may change again after the fault (a resume): the delay runs from the last change.
            last = max(s[0] for s in _states(unit, offset) if s[0] < ms)
            assert REST_MS[0] <= ms - last <= REST_MS[1] and ms - ended[0] >= REST_MS[0], _states(unit, offset)


def test_scenario_settings_apply_at_once_and_survive_a_restart(unit):
    """`PUT installer/led` shows within 1000 ms without a restart (spec `local-api`), and after a restart the start
    test, the state and the rest use the stored values."""
    offset = len(emu_log(unit))
    stored = _put(unit, 70)
    applied = _next(unit, offset, brightness=70, timeout_s=10)
    stored_ms = _match_ms(unit, re.compile(r"^\s*(\d+) INFO\s+\S+: config: SystemStored", re.M), offset, "the store")
    print(f"70 % shown {applied[0] - stored_ms} ms after the store")
    assert applied[0] - stored_ms <= SHOWN_MS, (applied, stored_ms)
    _figures(unit, "before the restart")

    banners, offset = emu_log(unit).count(BANNER), len(emu_log(unit))
    assert api(unit, "POST", RESTART, {}, session=True) == (202, {})
    _first_state_after_boot(unit, banners)
    offset += emu_log(unit)[offset:].rfind(BANNER)
    def shown():
        return next((s for s in _states(unit, offset) if s[1] != "White"), None)

    ms, _, _, _ = wait_until(shown, timeout_s=90, what="the state shown after the restart", step_s=0.3)
    assert [text for _, text in _lines(unit, offset)[:3]] == [
        f"test rgb=[{rgb}] brightness=70" for rgb in ("255, 0, 0", "0, 255, 0", "0, 0, 255")], _lines(unit, offset)[:4]
    assert all(s[3] == 70 for s in _states(unit, offset) if s[0] <= ms), _states(unit, offset)
    wait_until(lambda: api(unit, "GET", LED, session=True) == (200, stored), timeout_s=30, what="the stored settings",
               step_s=1)
    _next(unit, offset, brightness=REST)
    _figures(unit, "after the restart")
