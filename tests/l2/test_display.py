"""L2: Nova's text on the controller's display on the full chain (change m4-controller-display, task 1.6; spec
`controller-display`, design D2 to D5, fact F17), on `test_reset.chain_unit` (esp-emu with the `test` image,
nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator).

The relay answers `$F0`, `$FP` and `$FB` BY ITSELF, from the frame and the controller's limit of 10 words: the simulator
is not asked and no controller firmware runs. So this proves WHAT NOVA SENDS (two lines, a colour, who writes, and
when) and NOTHING OF WHAT A CONTROLLER DRAWS: no display, no font, no backlight, no controller menu, no fault screen of
its own over the text, no 9.0 `.core` build, no I2C time. All of that is L3 (tasks 3.x).

The oracles: the `screen:` line of the test image (what Nova wants), the relay's `screen` control command (what arrived)
and the `rapi: <ms> TX` lines (the frames and their guest time). The `3000 ms` of the spec are guest time.

One unit for all the scenarios, run in the order written, each starting where the one before ended, with a rest delay of
10 s; the address with only the access point up needs a boot of its own, first. L2 evidence only.
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1, NOVA_L2_AUGMENT=1 and NOVA_L2_SNTP=1 (ci-run.sh sets all four for `nova`),
esp32s3 only. Logs and `figures.txt` in `artifacts/display/`.
"""
import json
import os
import re
from pathlib import Path

import pytest

from console_support import api, emu_log, sim, stats, wait_kind
from ota_chain import ChainEmu, wait_confirmed, wait_lock_released
from sntp_server import SntpServer
from test_http import http_request_retry, wait_until
from test_led import LED_LINE, _error, _guest_past, _match_ms, _next, _put
from test_reset import CHARGE_WAIT_S, chain_unit
from test_schedule import (GATEWAY, PAUSE, PORT, RESUME, _command, _minutes_ahead, _put_schedule, _restart, _set_mode,
                           _slot, _waiting)
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_SNTP") != "1", reason="NOVA_L2_SNTP not set"),
]

DISPLAY = "/api/v1/installer/display-text"
SCREEN_LINE = re.compile(
    r'^\s*(\d+) INFO\s+\S*status_led: screen: (?:controller|nova colour=(\d) "(.*)" "(.*)")\s*$', re.M)
# A display frame Nova wrote: guest ms, command, arguments with their spaces.
TX = re.compile(r"^\s*\d+ INFO\s+rapi: (\d+) TX \$(F[0PB]) ([^\r\n]*?) :[0-9A-F]{2}\^[0-9A-F]{2}", re.M)
STORED = re.compile(r"^\s*(\d+) INFO\s+\S+: config: SystemStored", re.M)
LINK_NOT_UP = re.compile(r"charger: event \d+ Link\((?!Up)")
ADDRESS = re.compile(r"10\.0\.2\.\d+")
SESSION = re.compile(r"Session \d+\.\d kWh")
OWN = ["~" * 16] * 2  # the relay's mark of the controller's own text
VIOLET, TEAL = 5, 6  # `$FB` numbers
NORMAL, REST, REST_S = 40, 5, 10
SHOWN_MS = 3_000  # spec: a new state, and the controller's text back
RETRY_MS = 10_000  # design D3: silence after a refused display command
CHARGING = r"Charging +\d+\.\d A"


def _artifacts(name: str = "") -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "display" / name


@pytest.fixture(scope="module")
def unit():
    with SntpServer(PORT, ["good"]), \
            chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts("chain"), emu_timeout="1500s",
                       nvs_args=("--sntp-server", GATEWAY)) as raw:
        yield raw


def _wanted(unit, since: int = 0) -> list[tuple[int, str, int | None, list[str]]]:
    """(guest ms, writer, colour, lines of 16) of each `screen:` line after the console offset `since`."""
    return [(int(ms), "nova", int(colour), [first.ljust(16), second.ljust(16)]) if colour else
            (int(ms), "controller", None, OWN)
            for ms, colour, first, second in SCREEN_LINE.findall(emu_log(unit)[since:])]


def _sent(unit, since: int = 0) -> list[tuple[int, str, str]]:
    """(guest ms, command, arguments) of each display frame after the console offset `since`."""
    return [(int(ms), cmd, args) for ms, cmd, args in TX.findall(emu_log(unit)[since:])]


def _kinds(frames) -> list[str]:
    return [cmd if cmd != "F0" else f"F0 {args}" for _, cmd, args in frames]


def _relay(unit) -> dict:
    return json.loads(_control(unit["relay_ctl"], "screen").removeprefix("ok "))


def _shown(unit, since: int, first: str | None = None, colour: int | None = None, writer: str = "nova",
           timeout_s: float = 40) -> dict:
    """The relay has the last screen Nova wanted after `since`, with `writer`, this `colour` and a first line that
    matches `first`. Returns the relay's screen."""
    last: list = [None, None]

    def found():
        wanted = _wanted(unit, since)
        if not wanted:
            return None
        _, who, lit, lines = wanted[-1]
        got = _relay(unit)
        last[:] = wanted[-1][1:], got
        if (who, got) != (writer, {"writer": who, "colour": lit, "lines": lines}):
            return None
        if colour not in (None, got["colour"]) or first and not re.fullmatch(first, got["lines"][0].rstrip()):
            return None
        return got

    try:
        return wait_until(found, timeout_s=timeout_s, what=f"the display {writer} {colour} {first!r}", step_s=0.3)
    except AssertionError as e:
        raise AssertionError(f"{e}; wanted and received: {last}") from None


def _written_ms(unit, since: int, first: str) -> int:
    """Guest ms of the frame after `since` with which the first line read `first`: the frames replayed."""
    lines, start = list(OWN), len(_sent(unit)) - len(_sent(unit, since))
    for i, (ms, cmd, args) in enumerate(_sent(unit)):
        if cmd == "F0" and args != "0":
            lines = list(OWN)
        elif cmd == "FP":
            x, y, text = args.split(" ", 2)
            line, x = lines[int(y)], int(x)
            lines[int(y)] = (line[:x] + text + line[x + len(text):])[:16]
        if i >= start and re.fullmatch(first, lines[0].rstrip()):
            return ms
    raise AssertionError(f"never written: {first!r} in {_sent(unit, since)}")


def _choose(unit, text: str) -> int:
    """`PUT installer/display-text`; the guest ms of its store."""
    offset = len(emu_log(unit))
    choice = {"display_text": text, "off_at_rest": True}
    answer = api(unit, "PUT", DISPLAY, choice, session=True, timeout=30)
    assert answer == (200, choice), answer
    return _match_ms(unit, STORED, offset, "the choice stored")


def _event_ms(unit, since: int, status: str) -> int:
    pattern = re.compile(rf"^\s*(\d+) INFO\s+\S+: charger: event \d+ Status\({status}", re.M)
    return _match_ms(unit, pattern, since, f"the status {status}")


def _resume(unit) -> int:
    """`resume`, asked again until the minimum off time is over. Returns the console offset of the one accepted."""
    def accepted():
        offset = len(emu_log(unit))
        status, doc = api(unit, "POST", RESUME, {})
        assert status == 200 or doc["error"]["code"] == "too_soon", (status, doc)
        return offset if status == 200 else None

    return wait_until(accepted, timeout_s=90, what="the resume accepted", step_s=2)


def _taken(unit, since: int) -> None:
    """Nova has sent its `$F0 0` since `since`. To wait for before `_shown` where the relay may still hold, from
    before a restart of Nova, the very lines that it is about to write."""
    wait_until(lambda: "F0 0" in _kinds(_sent(unit, since)), timeout_s=60, what="the display taken again", step_s=0.3)


def _figures(unit, what: str) -> None:
    read = stats(unit)
    line = json.dumps({"display": what, "stack": read["stack"], "heap_free": read["heap"]["free"],
                       "heap_lowest": read["heap"]["min_free"]})
    print(line)
    with _artifacts("figures.txt").open("a") as f:
        f.write(line + "\n")


def test_scenario_only_the_access_point_gives_its_address():
    """"Home network lost": no stored network, so the second line gives the access point's address, in its turn."""
    with chain_unit(Path(os.environ.get("NOVA_L2_IMAGE", "")), _artifacts("access-point"), emu_timeout="600s",
                    access_point=True) as unit:
        status, _, doc = http_request_retry(unit["port"], "PUT", DISPLAY, host=unit["host"], timeout=30,
                                            headers={"Content-Type": "application/json", **unit["auth"]},
                                            body=json.dumps({"display_text": "en", "off_at_rest": True}).encode())
        assert (status, doc) == (200, {"display_text": "en", "off_at_rest": True}), (status, doc)
        wait_until(lambda: _relay(unit)["lines"][1].rstrip() == "192.168.4.1", timeout_s=60,
                   what="the address of the access point", step_s=0.3)
        assert not [w for w in _wanted(unit) if ADDRESS.search(w[3][1])], _wanted(unit)


def test_scenario_the_default_leaves_the_display_to_the_controller(unit):
    """Design D5: with the controller's own text, one `$F0 1` after the sync and no other display command, through the
    start of a charge."""
    wait_confirmed(ChainEmu(unit))
    wait_lock_released(ChainEmu(unit), 90)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the first charge")
    assert _kinds(_sent(unit)) == ["F0 1"], _sent(unit)
    assert [w[1] for w in _wanted(unit)] == ["controller"], _wanted(unit)
    assert _relay(unit) == {"writer": "controller", "colour": None, "lines": OWN}


def test_scenario_a_charge_is_written_and_stays_lit(unit):
    """"Charging" and "Long charge": the state and its current in teal within 3000 ms of the choice, and past the rest
    of the LEDs the backlight stays on and the second line goes on turning."""
    offset = len(emu_log(unit))
    _put(unit, NORMAL, REST, REST_S)
    stored = _choose(unit, "en")
    _shown(unit, offset, CHARGING, TEAL)
    took = _written_ms(unit, offset, CHARGING) - stored
    print(f"charging written {took} ms after the choice is stored")
    assert took <= SHOWN_MS, (took, _sent(unit, offset))
    assert _kinds(_sent(unit, offset))[0] == "F0 0", _sent(unit, offset)

    resting = len(emu_log(unit))
    rest = _next(unit, offset, brightness=REST)
    _guest_past(unit, rest[0] + 12_000)
    _shown(unit, offset, CHARGING, TEAL)
    seconds = {w[3][1].rstrip() for w in _wanted(unit, resting)}
    print(f"second lines of a charge: {seconds}")
    assert any(ADDRESS.fullmatch(s) for s in seconds), seconds
    assert {w[2] for w in _wanted(unit, offset)} == {TEAL}, _wanted(unit, offset)


def test_scenario_a_pause_by_the_user(unit):
    """"Paused by the user": from the longer text of a charge, lit violet and "Paused" within 3000 ms, nothing left of
    the text before; a resume goes back to the charge."""
    offset = len(emu_log(unit))
    _command(unit, PAUSE, {})
    _shown(unit, offset, "Paused", VIOLET)
    event = _event_ms(unit, offset, r"Paused \{ cause: UserPause")
    took = _written_ms(unit, offset, "Paused") - event
    lit = next(ms for ms, cmd, args in _sent(unit, offset) if (cmd, args) == ("FB", str(VIOLET)))
    print(f"`Paused` written {took} ms after the pause, the backlight {lit - event} ms")
    assert took <= SHOWN_MS and lit - event <= SHOWN_MS, (took, lit - event)

    offset = _resume(unit)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the resumed charge")
    _shown(unit, offset, CHARGING, TEAL)


def test_scenario_a_pause_by_the_schedule_rotates_then_goes_dark(unit):
    """"Waiting for the schedule": violet, "Scheduled later" within 3000 ms, the energy, the start and the address in
    turn; 10 s later the backlight is off, the text stays and the turn stops ("Nobody there"). A pause asked then is
    written on the dark display (the colour of the LEDs does not change, so nothing wakes it) with no start left."""
    offset = len(emu_log(unit))
    slot = _slot(_minutes_ahead(30))
    _put_schedule(unit, slot)
    _set_mode(unit, "scheduled")
    _waiting(unit)
    _shown(unit, offset, "Scheduled later")
    took = _written_ms(unit, offset, "Scheduled later") - _event_ms(unit, offset, r"Paused \{ cause: Gate")
    print(f"`Scheduled later` written {took} ms after the pause")
    assert took <= SHOWN_MS, (took, _sent(unit, offset))

    wait_until(lambda: _wanted(unit, offset)[-1][2] == 0, timeout_s=60, what="the backlight off", step_s=0.3)
    screens = [w for w in _wanted(unit, offset) if w[3][0].rstrip() == "Scheduled later"]
    seconds = {w[3][1].rstrip() for w in screens}
    starts = "Starts %02d:%02d" % divmod(slot[0], 60)
    print(f"second lines while waiting: {seconds}")
    assert starts in seconds, (starts, seconds)
    assert any(ADDRESS.fullmatch(s) for s in seconds) and any(SESSION.fullmatch(s) for s in seconds), seconds
    assert screens[-1][2] == 0 and VIOLET in [w[2] for w in screens], screens
    _shown(unit, offset, "Scheduled later", 0)

    resting, dark = len(emu_log(unit)), _wanted(unit)[-1][0]
    _guest_past(unit, dark + 9_000)
    assert _wanted(unit, resting) == [], _wanted(unit, resting)
    # Only the repeat of every minute writes the lines of a dark display again.
    kinds = _kinds(_sent(unit, resting))
    assert not kinds or kinds[0] == "F0 0", kinds

    offset = len(emu_log(unit))
    _command(unit, PAUSE, {})
    screen = _shown(unit, offset, "Paused", 0)
    assert not screen["lines"][1].startswith("Starts"), screen
    offset = _resume(unit)
    _shown(unit, offset, "Scheduled later")
    offset = len(emu_log(unit))
    _set_mode(unit, "normal")
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge in mode Normal")
    _shown(unit, offset, CHARGING, TEAL)


def test_scenario_a_fault_is_the_controllers_and_its_end_nova_s(unit):
    """"Faults are shown by the controller": one `$F0 1` and nothing else while the fault lasts, then `$F0 0` and both
    lines again."""
    offset = len(emu_log(unit))
    _error(unit, "trigger", {"error": "gfci"})
    _shown(unit, offset, writer="controller")
    fault = _sent(unit, offset)[0][0]
    _guest_past(unit, fault + 8_000)
    assert _kinds(_sent(unit, offset)) == ["F0 1"], _sent(unit, offset)
    assert _relay(unit) == {"writer": "controller", "colour": None, "lines": OWN}

    offset = len(emu_log(unit))
    _error(unit, "clear")
    for path in ("/api/ev/connect", "/api/ev/request_charge"):
        sim(unit, path)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the fault")
    screen = _shown(unit, offset, CHARGING, TEAL, timeout_s=60)
    assert _kinds(_sent(unit, offset))[0] == "F0 0" and "~" not in "".join(screen["lines"]), _sent(unit, offset)


def test_scenario_a_controller_restart(unit):
    """"Controller restart": the relay gives the display back to its controller, Nova takes it again after the resync."""
    offset = len(emu_log(unit))
    assert _control(unit["relay_ctl"], "reboot nolock") == "ok"
    _taken(unit, offset)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the controller's restart")
    screen = _shown(unit, 0, CHARGING, TEAL, timeout_s=60)
    assert "~" not in "".join(screen["lines"]), screen
    _figures(unit, "english, before a restart of nova")


def test_scenario_french_then_the_controllers_text_across_restarts_of_nova(unit):
    """French applies without a restart and after one; "Turned off": the controller's text is back within 3000 ms, and
    after a restart of Nova only one `$F0 1` leaves."""
    offset = len(emu_log(unit))
    _choose(unit, "fr")
    _shown(unit, offset, r"En charge +\d+,\d A", TEAL)

    offset = _restart(unit)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the restart")
    _taken(unit, offset)
    _shown(unit, offset, r"En charge +\d+,\d A", TEAL, timeout_s=60)

    offset = len(emu_log(unit))
    stored = _choose(unit, "controller")
    _shown(unit, offset, writer="controller")
    back = next(ms for ms, cmd, args in _sent(unit, offset) if (cmd, args) == ("F0", "1"))
    print(f"`$F0 1` {back - stored} ms after the choice is stored")
    assert back - stored <= SHOWN_MS, (back, stored)
    assert _relay(unit) == {"writer": "controller", "colour": None, "lines": OWN}
    _figures(unit, "french, before a restart of nova")

    offset = _restart(unit)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the restart")
    given = wait_until(lambda: _sent(unit, offset), timeout_s=30, what="the display command of the sync", step_s=0.3)
    _guest_past(unit, given[0][0] + 8_000)
    assert _kinds(_sent(unit, offset)) == ["F0 1"], _sent(unit, offset)


def test_scenario_german_and_spanish_without_a_pack(unit):
    """`controller-display` "No Internet" (change `m6-language-packs`, task 9.4): no language is kept, and the display is
    in the one chosen within 3000 ms: a charge and a pause, in German then in Spanish."""
    assert api(unit, "GET", "/api/v1/info")[1]["languages"] == []
    offset = len(emu_log(unit))
    stored = _choose(unit, "de")
    _shown(unit, offset, r"Laedt +\d+,\d A", TEAL)
    assert _written_ms(unit, offset, r"Laedt +\d+,\d A") - stored <= SHOWN_MS
    offset = len(emu_log(unit))
    _command(unit, PAUSE, {})
    german = _shown(unit, offset, "Pausiert", VIOLET)["lines"]
    offset = len(emu_log(unit))
    stored = _choose(unit, "es")
    spanish = _shown(unit, offset, "En pausa", VIOLET)["lines"]
    assert _written_ms(unit, offset, "En pausa") - stored <= SHOWN_MS
    offset = _resume(unit)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the resumed charge")
    print(f"German: {german}; Spanish: {spanish}, then {_shown(unit, offset, r'Cargando +\d+,\d A', TEAL)['lines']}")
    offset = len(emu_log(unit))
    _choose(unit, "controller")  # as the next test expects it
    _shown(unit, offset, writer="controller")


def test_scenario_a_refused_text_is_tried_every_ten_seconds(unit):
    """Design D3: a relay that refuses `$FP`. A retry every 10 s, the link stays up and the charge is driven as before;
    once accepted, both lines appear."""
    assert _control(unit["relay_ctl"], "lcd-build off") == "ok"
    offset = len(emu_log(unit))
    _choose(unit, "en")
    first = wait_until(lambda: next((f for f in _sent(unit, offset) if f[1] == "FP"), None), timeout_s=30,
                       what="a first `$FP`", step_s=0.3)
    _guest_past(unit, first[0] + 2 * RETRY_MS + 2_000)
    frames = [f for f in _sent(unit, offset) if f[0] >= first[0]]
    gaps = [b[0] - a[0] for a, b in zip(frames, frames[1:])]
    print(f"{len(frames)} display commands refused, gaps {gaps} ms")
    assert len(frames) >= 3 and {f[1] for f in frames} == {"FP"} and min(gaps) >= RETRY_MS, (frames, gaps)
    assert _relay(unit) == {"writer": "nova", "colour": None, "lines": OWN}

    _command(unit, PAUSE, {})
    wait_kind(unit, "paused", 15, "the pause while the display refuses")
    assert not LINK_NOT_UP.search(emu_log(unit)[offset:])

    assert _control(unit["relay_ctl"], "lcd-build on") == "ok"
    screen = _shown(unit, offset, "Paused", VIOLET, timeout_s=30)
    assert "~" not in "".join(screen["lines"]), screen
    _figures(unit, "end")


def test_scenario_no_frame_was_over_the_controllers_ten_words(unit):
    """F17: over the whole run, no command of more than 10 words, the command and the sequence id included."""
    words = [len(f"${cmd} {args}".split(" ")) + 1 for _, cmd, args in _sent(unit)]
    print(f"{len(words)} display commands, at most {max(words)} words")
    assert words and max(words) <= 10, max(words)
