"""What the L2 files of the access by badge share (change `m4-rfid`, tasks 3.2, 4.1, 4.2): a fresh unit on the full
chain per test (`test_reset.chain_unit`), the simulated reader (`POST /debug/rfid`), and the oracles: `rfid` of
`GET /api/v1/state`, Nova's frames at the relay and the console lines `rfid: ...`.

The times of the console lines and `uptime_ms` are the guest's: esp-emu runs at its own speed.
"""
import contextlib
import json
import os
import re
from pathlib import Path

from console_support import (api, bodies, emu_log, relay_len, relay_text, state, stats, wait_kind,
                             without_timestamps)
from test_http import http_request, wait_until
from test_reset import CHARGE_WAIT_S, chain_unit

# `nova-nvs` `RFID_FIXTURE_BADGES` ("Test A", "Test B"), a number no badge has, and one for an addition.
BADGE_A, BADGE_B, UNKNOWN, NEW = "04a1b2c3d4e5f6", "5a6b7c8d", "c0ffee11", "0badc0de"
NAMES = ("Test A", "Test B")
KNOWN_LINE, UNKNOWN_LINE = "rfid: badge presented, known: true", "rfid: badge presented, known: false"
ADDITION_LINE = "rfid: badge presented to the addition"
FAILED_LINE, ANSWERS_LINE = "rfid: the reader failed", "rfid: the reader answers"
RESUME = "/api/v1/commands/resume"
ACCESS = "/api/v1/installer/rfid"
REMOVE, SCAN, CANCEL = f"{ACCESS}/remove", f"{ACCESS}/scan", f"{ACCESS}/cancel"
# Long enough for three empty polls spanning 1 s (design D7), with the 250 ms between polls.
CLEAR_MS = 1500
# The controller's off time before Nova enables it again (charge-control D11), and a margin.
MIN_OFF_MS = 31_000


def artifacts(name: str) -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts"))
    return base / "rfid" / re.sub(r"[^\w.-]+", "_", name.removeprefix("test_scenario_")).strip("_")


@contextlib.contextmanager
def rfid_unit(name: str, access: str = "required", image: str | None = None, nvs_args: tuple[str, ...] = (), **kw):
    """A unit of its own with the access record `access` (`nova-nvs --rfid free|required|remote`), a vehicle plugged
    in and asking for charge; yields once the reader is judged to work."""
    image = Path(image or os.environ.get("NOVA_L2_IMAGE", ""))
    with chain_unit(image, artifacts(name), nvs_args=("--rfid", access, *nvs_args),
                    **{"emu_timeout": "900s", **kw}) as unit:
        wait_access(unit, "off" if access == "free" else "waiting")
        yield unit


# ---- the reader --------------------------------------------------------------------------------------------------

def reader(unit, badge: str | None = None, mode: str = "ok") -> None:
    status, doc = api(unit, "POST", "/debug/rfid", {"reader": mode, "badge": badge})
    assert (status, doc) == (200, {"badge": badge is not None}), (status, doc)


def guest_ms(unit) -> int:
    return stats(unit)["uptime_ms"]


def guest_sleep(unit, ms: int) -> None:
    until = guest_ms(unit) + ms
    wait_until(lambda: guest_ms(unit) >= until, timeout_s=300, what=f"{ms} ms of guest time", step_s=0.2)


def present(unit, badge: str, line: str | None = None) -> None:
    """A clear field, then `badge` in it; returns once Nova saw the presentation."""
    reader(unit)
    guest_sleep(unit, CLEAR_MS)
    line = line or (KNOWN_LINE if badge in (BADGE_A, BADGE_B) else UNKNOWN_LINE)
    seen = emu_log(unit).count(line)
    reader(unit, badge)
    wait_until(lambda: emu_log(unit).count(line) == seen + 1, timeout_s=30, what=f"`{line}`", step_s=0.1)


# ---- the unit ----------------------------------------------------------------------------------------------------

def access(unit) -> str:
    return state(unit)["rfid"]


def kind(unit) -> str:
    return state(unit)["status"]["kind"]


def wait_access(unit, name: str, timeout_s: float = 60) -> None:
    wait_until(lambda: access(unit) == name, timeout_s=timeout_s, what=f"rfid `{name}`", step_s=0.2)


def cmds(unit, start: int) -> list[str]:
    """The bodies of the commands Nova sent after offset `start` of the relay log."""
    return bodies(relay_text(unit, start))


def wait_cmd(unit, start: int, cmd: str, timeout_s: float = CHARGE_WAIT_S) -> None:
    wait_until(lambda: cmd in cmds(unit, start), timeout_s=timeout_s, what=f"`${cmd}`", step_s=0.3)


def charge(unit, badge: str = BADGE_A) -> int:
    """A known `badge` (also one added during the test) starts a charge; returns the relay offset from before the
    tap."""
    start = relay_len(unit)
    present(unit, badge, KNOWN_LINE)
    wait_cmd(unit, start, "FE")
    wait_kind(unit, "charging", CHARGE_WAIT_S)
    assert access(unit) == "granted"
    return start


def wait_stopped(unit, start: int, name: str = "waiting", timeout_s: float = 90) -> None:
    """The permission ended: `$FS` after offset `start`, the state back to `name` and no charge."""
    wait_cmd(unit, start, "FS", timeout_s)
    wait_access(unit, name)
    wait_until(lambda: kind(unit) != "charging", timeout_s=timeout_s, what="the charge stopped", step_s=0.3)


def stop(unit, badge: str = BADGE_A) -> None:
    """`badge` ends the permission."""
    start = relay_len(unit)
    present(unit, badge, KNOWN_LINE)
    wait_stopped(unit, start)


def assert_nothing_starts(unit, start: int, ms: int = 3000) -> None:
    """For `ms` of guest time: no `$FE` since offset `start`, no permission and no charge."""
    guest_sleep(unit, ms)
    assert "FE" not in cmds(unit, start), cmds(unit, start)
    assert access(unit) != "granted" and kind(unit) != "charging", state(unit)


def resume(unit) -> tuple[int, dict]:
    return api(unit, "POST", RESUME, {})


def wait_vehicle_seen(unit) -> None:
    """A remote start needs the vehicle to be seen, and the boot lock hides it: Nova releases it (`$SB`) once it has
    paused for the gate and the minimum off time has passed. Then the next readings."""
    wait_cmd(unit, 0, "SB", 150)
    guest_sleep(unit, 6000)


def assert_refused_by_the_gate(unit) -> None:
    start = relay_len(unit)
    status, doc = resume(unit)
    assert (status, doc["error"]["code"]) == (409, "gate_closed") and "rfid" in doc["error"]["gates"], (status, doc)
    assert_nothing_starts(unit, start, 2000)


def installer(unit, method: str, path: str, body: dict | None = None) -> tuple[int, dict]:
    return api(unit, method, path, body, session=True, timeout=30)


def document(unit) -> dict:
    status, doc = installer(unit, "GET", ACCESS)
    assert status == 200, (status, doc)
    return doc


def console_lines(unit, pattern: str) -> list[tuple[int, str]]:
    """(guest ms, the match) of every console line that `pattern` finds."""
    found = []
    for line in emu_log(unit).splitlines():
        m = re.match(r"^ *(\d+) ", line)
        if m and (hit := re.search(pattern, line)):
            found.append((int(m.group(1)), hit.group(0)))
    return found


def assert_no_identity(text: str, names: tuple[str, ...] = NAMES) -> None:
    """No badge number, in hex or as the list of its bytes, and no name."""
    low = text.lower()
    for number in (BADGE_A, BADGE_B, UNKNOWN, NEW):
        spaced = ", ".join(str(int(number[i:i + 2], 16)) for i in range(0, len(number), 2))
        assert number not in low and spaced not in low, "a badge number shows"
    for name in names:
        assert name.lower() not in low, f"the name {name} shows"


def assert_console_private(unit, names: tuple[str, ...] = NAMES) -> None:
    assert_no_identity(without_timestamps(emu_log(unit)), names)


def public_state(unit) -> str:
    status, _, doc = http_request(unit["port"], "GET", "/api/v1/state")
    assert status == 200, (status, doc)
    return json.dumps(doc)


def wait_banner(unit, banners: int, timeout_s: float = 180) -> None:
    wait_until(lambda: emu_log(unit).count("nova-esp32 ") > banners, timeout_s=timeout_s, what="the unit to restart")


def ready_again(unit) -> None:
    """After a restart: the API answers, the link is up and the reader is judged."""
    wait_until(lambda: (s := state(unit))["link"] == "up" and s["rfid"] != "reader_error", timeout_s=120,
               what="the unit ready again", step_s=0.5)
