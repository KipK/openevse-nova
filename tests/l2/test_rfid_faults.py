"""L2: the permission through faults and restarts (change `m4-rfid`, tasks 2.6 and 4.1; spec `rfid-access`): unplug,
a reader lost before and during a charge, a restart of the controller and of Nova, a stop tap while the RAPI link is
cut, and an edit of the list racing a tap. Also an Off and a restart with a reader stuck in a transfer (change
`m4-reader-bus-guard`, task 2.1). A unit of its own per test.

L2 evidence only: the relay's model of the controller's restart and of the cut.
Needs NOVA_L2_HTTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1, esp32s3 only.
"""
import os
import threading

import pytest

from console_support import api, emu_log, plug_and_charge, relay_len, sim, state
from rfid_support import (BADGE_A, BADGE_B, CLEAR_MS, KNOWN_LINE, MIN_OFF_MS, NAMES, REMOVE, UNKNOWN_LINE, access,
                          assert_nothing_starts, charge, cmds, document, guest_sleep, installer, kind, present, reader,
                          ready_again, rfid_unit, wait_access, wait_banner, wait_stopped)
from test_http import wait_until
from test_reset import _login, _off, _restart_and_wait, _settled
from test_smoke_chain import _control

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]


def _wait_kind(unit, expected: str, timeout_s: float = 90) -> None:
    wait_until(lambda: kind(unit) == expected, timeout_s=timeout_s, what=f"status {expected}", step_s=0.3)


def test_scenario_the_permission_ends_with_the_connection(request):
    """Unplug ends it: the next car waits for its own badge."""
    with rfid_unit(request.node.name) as unit:
        charge(unit)
        sim(unit, "/api/ev/disconnect")
        _wait_kind(unit, "disconnected")
        wait_access(unit, "waiting", 90)
        start = relay_len(unit)
        plug_and_charge(unit)
        _wait_kind(unit, "paused")
        assert_nothing_starts(unit, start, MIN_OFF_MS)
        charge(unit)


def test_scenario_a_reader_lost_during_a_charge(request):
    """The charge goes on; after the unplug the next car cannot start until the reader works, and then only by a new
    presentation."""
    with rfid_unit(request.node.name) as unit:
        start = charge(unit)
        lost = relay_len(unit)
        reader(unit, mode="failed")
        guest_sleep(unit, 20_000)
        assert document(unit)["reader_ok"] is False, "the reader is not judged failed: nothing tested"
        assert access(unit) == "granted" and kind(unit) == "charging" and "FS" not in cmds(unit, lost)

        sim(unit, "/api/ev/disconnect")
        wait_access(unit, "reader_error", 90)
        start = relay_len(unit)
        plug_and_charge(unit)
        _wait_kind(unit, "paused")
        assert_nothing_starts(unit, start, MIN_OFF_MS)

        reader(unit)
        wait_access(unit, "waiting")
        assert_nothing_starts(unit, start, 3000)
        charge(unit)


def test_scenario_a_controller_restart_ends_the_permission(request):
    """The controller restarts during the charge: paused, and a new badge is needed."""
    with rfid_unit(request.node.name) as unit:
        charge(unit)
        start = relay_len(unit)
        assert _control(unit["relay_ctl"], "reboot") == "ok"
        wait_stopped(unit, start)
        assert_nothing_starts(unit, start, MIN_OFF_MS)
        charge(unit)


def test_scenario_a_nova_restart_ends_the_permission(request):
    """An installer restart during the charge: the new boot's first target is pause, and a new badge is needed."""
    with rfid_unit(request.node.name) as unit:
        charge(unit)
        banners, start = emu_log(unit).count("nova-esp32 "), relay_len(unit)
        status, doc = installer(unit, "POST", "/api/v1/installer/restart", {})
        assert status == 202, (status, doc)
        wait_banner(unit, banners)
        ready_again(unit)
        wait_stopped(unit, start)
        assert_nothing_starts(unit, start, MIN_OFF_MS)
        charge(unit)


def test_scenario_a_restart_with_a_reader_stuck_in_a_transfer(request):
    """The transfer never ends: a login passes, the Off is stored and Nova restarts all the same, still in mode Off, and
    the reader of the new boot answers."""
    with rfid_unit(request.node.name) as unit:
        reader(unit, mode="stalled")
        guest_sleep(unit, 1000)
        unit["auth"] = _login(unit["port"])
        _off(unit)
        console = _restart_and_wait(unit)
        assert "restart: the badge reader did not end its transfer, restarting anyway" in console, \
            "the restart did not wait for the reader: nothing tested"
        _settled(console)
        wait_until(lambda: state(unit)["mode"] == "off", timeout_s=60, what="mode Off after the restart", step_s=0.5)
        wait_until(lambda: document(unit)["reader_ok"], timeout_s=60, what="the reader answering", step_s=0.5)


def test_scenario_a_stop_tap_during_a_link_cut(request):
    """The permission ends at once with the link down, the pause follows when it is back, and nothing restarts."""
    with rfid_unit(request.node.name) as unit:
        charge(unit)
        assert _control(unit["relay_ctl"], "cut 15") == "ok"
        wait_until(lambda: state(unit)["link"] == "down", timeout_s=30, what="the link down", step_s=0.3)
        start = relay_len(unit)
        present(unit, BADGE_A)
        wait_access(unit, "waiting", 10)
        assert state(unit)["link"] == "down", "the link came back before the tap was judged: nothing tested"
        wait_stopped(unit, start, timeout_s=150)
        assert_nothing_starts(unit, start, MIN_OFF_MS)


def test_scenario_an_edit_that_races_a_tap(request):
    """The badge is presented between the staging of its removal and the store: it is still known, its permission ends
    with the removal, and the number is unknown afterwards."""
    with rfid_unit(request.node.name) as unit:
        status, doc = api(unit, "POST", "/debug/config-delay", {"ms": 5000})
        assert status == 200, (status, doc)
        reader(unit)
        guest_sleep(unit, CLEAR_MS)
        start, presented, log_from = relay_len(unit), emu_log(unit).count(KNOWN_LINE), len(emu_log(unit))
        answer: list = []
        removal = threading.Thread(target=lambda: answer.append(installer(unit, "POST", REMOVE, {"name": NAMES[0]})))
        removal.start()

        def staged() -> bool:
            # A second change is refused while one is staged; before that this one finds no such badge.
            status, doc = installer(unit, "POST", REMOVE, {"name": "nobody"})
            return doc["error"]["code"] == "busy"

        wait_until(staged, timeout_s=30, what="the removal staged", step_s=0.1)
        reader(unit, BADGE_A)
        removal.join(timeout=120)
        assert answer and answer[0][0] == 200 and answer[0][1]["badges"] == [NAMES[1]], answer
        assert emu_log(unit).count(KNOWN_LINE) == presented + 1, "the badge was not presented as known"
        console = emu_log(unit)[log_from:]
        assert -1 < console.find(KNOWN_LINE) < console.find("config: RfidStored"), "the tap missed the store"
        wait_access(unit, "waiting")
        wait_until(lambda: kind(unit) != "charging", timeout_s=90, what="no charge", step_s=0.3)
        sent = cmds(unit, start)
        if "FE" in sent:
            assert "FS" in sent[sent.index("FE"):], sent
        assert_nothing_starts(unit, relay_len(unit), MIN_OFF_MS)
        present(unit, BADGE_A, UNKNOWN_LINE)
        charge(unit, BADGE_B)
