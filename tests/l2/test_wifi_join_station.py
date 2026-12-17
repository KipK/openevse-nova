"""L2: the setup that nobody finishes, then the live Wi-Fi join through the station (change m1-setup-network, tasks
4.4 "Nobody finishes the setup" and 4.2; design D5, D6, I4, I8, I11, S6; specs `network` "Nova restarts after a join made
on the access point", "A Wi-Fi join through the station lets its reply out first", "A failed Wi-Fi join changes
nothing", `local-api` "Join accepted through the station").

One unit, claimed, with no stored network, in two phases that share it and run in file order:
1. Over its access point (esp-emu's station joined to it) the test sets the 3.5 override `/debug/join-restart-delay`
   to 10 s, joins `myssid` and leaves it alone. The access point stays up, the unattended restart comes 10 s after
   the join, the unit boots on the stored network (the stored record, passphrase included, is what joins esp-emu's
   `myssid` after the restart: it needs `mypassword`), and the access point does not come up again.
2. The forward is now through the station (the access point is down). The joins run there: the 202 with its number
   arrives, 1 s later the station leaves its network and comes back (I4, F39), the join ends `joined` with no
   restart (the override is set again, so a restart would come after 10 s: none within 25 s), a wrong password
   ends `wrong_password` in about 21 s with the stored record byte for byte unchanged and the station back on
   `myssid`.

S6 (stale lease): esp-emu has one network, so a join to a second one that could leave the first one's address behind
cannot be made. What L2 checks is the order the design relies on: the station link goes down after the grace, comes back up,
and only then does the join report `joined` (log: `join N started through the station`, `link_up = false`,
`link_up = true`, `joined and stored`). A stale address taken for the candidate's is L1 (the driver's model tests)
and L3 (7.7).

L2 evidence only. Switched on by NOVA_L2_HTTP=1, esp32s3 only. Logs in `artifacts/wifi-join-station/`.
"""
import json
import os
import re
import time

import pytest

from join_support import (BANNER, EMU_PSK, EMU_SSID, SYSTEM, after_last_boot, api, dump_nvs, info, join, line_ms, login,
                          scan_for_secrets, wait_outcome, workdir_for)
from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import AP_ADDRESS, DEFAULT_AP_PSK, STATION, Emu, _info_ok, chip, image, wait_until  # noqa: F401
from test_network import _console

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

WRONG_PSK = "L2-wrong-psk-77"
RESTART_DELAY_S = 10
# The grace of a join through the station (design D5 step 1), the unattended restart's wait in the idle case.
JOIN_GRACE_MS = 1000


@pytest.fixture(scope="module")
def workdir():
    return workdir_for("wifi-join-station")


def _log(unit) -> str:
    return unit["emu"].log.read_text(errors="replace")


def _set_delay(port: int, host: str, seconds: int) -> None:
    status, doc = api(port, host, "POST", "/debug/join-restart-delay", {"s": seconds})
    assert (status, doc) == (200, {"join_restart_delay_s": seconds}), (status, doc)


@pytest.fixture(scope="module")
def unit(image, chip, workdir):
    """Phase 1 run to its end: the unit joined `myssid` over its access point, restarted by itself, is on the station.
    Yields what phase 1 recorded; `auth` is a session on the station side."""
    nvs = nova_nvs_image(workdir, "setup", [])
    flash = copy_with_nvs(image, workdir, "setup", nvs)
    emu = Emu(chip, flash, workdir / "setup.log", ap_password=DEFAULT_AP_PSK, timeout_s=1200, control=True)
    unit = {"emu": emu, "port": emu.port}
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        auth = login(emu.port, AP_ADDRESS)
        _set_delay(emu.port, AP_ADDRESS, RESTART_DELAY_S)
        status, doc = join(emu.port, AP_ADDRESS, auth, EMU_SSID, EMU_PSK)
        assert status == 202, (status, doc)
        n = doc["join"]
        wait_outcome(emu.port, AP_ADDRESS, n)
        banners = _log(unit).count(BANNER)
        joined_ms = line_ms(_log(unit), rf"join {n} joined and stored")
        wait_until(lambda: _log(unit).count(BANNER) > banners, timeout_s=90, what="the unattended restart", step_s=0.5)
        first_boot = _log(unit)[:_log(unit).rfind(BANNER)]
        due_ms = line_ms(first_boot, r"wifi: setup restart due", joined_ms)
        wait_until(lambda: (lambda d: d["network"]["station"] or None)(info(emu.port, STATION)), timeout_s=90,
                   what="the station address after the restart")
        unit.update(join=n, joined_ms=joined_ms, due_ms=due_ms, first_boot=first_boot, banners=banners + 1,
                    auth=login(emu.port, STATION), bodies=[])
        _set_delay(emu.port, STATION, RESTART_DELAY_S)
        yield unit
    finally:
        emu.stop()


# --- phase 1: nobody finishes the setup -----------------------------------------------------------------------------

def test_scenario_nobody_finishes_the_setup(unit):
    """Spec "Nobody finishes the setup" (I11, D6): a join succeeds with the access point up and no restart is requested;
    with the 3.5 override at 10 s Nova restarts 10 s after the join (the console's `setup restart due` line, in device
    time, 10,000 to 12,000 ms after `joined and stored`), once, joins the stored network and the access point does
    not come up again (no `access point ... up` line after the restart, `info.network.access_point` null). The stored
    passphrase is the one that joined: esp-emu's `myssid` accepts only `mypassword`."""
    gap = unit["due_ms"] - unit["joined_ms"]
    print(f"nobody finishes: restart due {gap} ms after the join (override {RESTART_DELAY_S} s)")
    assert RESTART_DELAY_S * 1000 <= gap <= RESTART_DELAY_S * 1000 + 2000, gap
    assert re.search(r"restart: unattended, waiting up to 60 s", unit["first_boot"]), "not the patient restart"
    time.sleep(20)  # a second restart would show now
    text = _log(unit)
    assert text.count(BANNER) == unit["banners"], f"{text.count(BANNER) - unit['banners'] + 1} restarts, expected 1"
    boot = after_last_boot(text)
    assert re.search(r"wifi: station network stored: true", boot), boot[:1500]
    assert not re.search(r"wifi: access point '[^']+' up", boot), "the access point came up after the restart"
    doc = info(unit["port"], STATION)
    assert doc["network"]["access_point"] is None, doc["network"]
    station = doc["network"]["station"]
    assert station["ssid"] == EMU_SSID and station["ipv4"] == STATION, station
    status, system = api(unit["port"], STATION, "GET", SYSTEM, auth=unit["auth"])
    assert status == 200 and system["wifi_ssid"] == EMU_SSID and system["wifi_psk_set"] is True, system
    # The access point address is not a name of the unit on the station (I19).
    status, doc = api(unit["port"], AP_ADDRESS, "GET", "/api/v1/info")
    assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (status, doc)


# --- phase 2: through the station -----------------------------------------------------------------------------------

def test_scenario_stored_password_kept_only_for_the_stored_network_through_the_station(unit):
    """Spec "Stored password kept only for the stored network", through the station: another SSID with no `wifi_psk` is
    422 `invalid_field` `wifi_psk` and starts nothing."""
    before = info(unit["port"], STATION)["network"]["join"]
    status, doc = join(unit["port"], STATION, unit["auth"], "someone-elses-net", None)
    assert (status, doc["error"]["code"], doc["error"]["field"]) == (422, "invalid_field", "wifi_psk"), doc
    assert info(unit["port"], STATION)["network"]["join"] == before


def test_scenario_join_accepted_through_the_station(unit):
    """Specs "Join accepted through the station" and "Join through the station" (I4, F39, S6): a rejoin of the stored
    network without a `wifi_psk` is accepted; the 202 with its number reaches the client; the station leaves its
    network exactly after the 1 s grace (device log: `link_up = false` 1,000 ms after `join N started through the
    station`), the link comes back up and only then does the join report `joined and stored`; the outcome is
    `joined` and the station has its address again."""
    port, auth = unit["port"], unit["auth"]
    began = time.monotonic()
    status, doc = join(port, STATION, auth, EMU_SSID, None, timeout=15)
    answered = time.monotonic() - began
    assert status == 202 and set(doc) == {"join"} and doc["join"] >= 1, (status, doc)  # numbers start again at each boot
    assert answered < 3.0, f"the 202 took {answered:.2f} s"
    n = doc["join"]
    samples, took = wait_outcome(port, STATION, n)
    assert samples[-1][1] == {"join": n, "state": "joined"}, samples[-1]
    text = _log(unit)
    started = line_ms(text, rf"join {n} started through the station")
    down = line_ms(text, r"^link_up = false", started)
    up = line_ms(text, r"^link_up = true", down)
    stored = line_ms(text, rf"join {n} joined and stored", started)
    print(f"join accepted through the station: 202 after {answered * 1000:.0f} ms (host); device: started {started}, link down +{down - started} ms, "
          f"link up +{up - started} ms, joined +{stored - started} ms; outcome after {took:.1f} s")
    assert JOIN_GRACE_MS <= down - started <= JOIN_GRACE_MS + 250, f"the station left after {down - started} ms"
    assert started < down <= up <= stored, (started, down, up, stored)
    station = wait_until(lambda: info(port, STATION)["network"]["station"], timeout_s=20, what="the station again")
    assert station["ssid"] == EMU_SSID and station["ipv4"] == STATION, station


def test_scenario_join_through_the_station_needs_no_restart(unit):
    """Specs "Join through the station" and "Station-side join needs no restart" (I11): `myssid` with the right password
    ends `joined`, `info.network.station` and `GET installer/system` show the network (the password only as set), and
    with the override at 10 s no restart comes within 25 s (the same override restarted the unit after a setup join)."""
    port, auth = unit["port"], unit["auth"]
    banners = _log(unit).count(BANNER)
    status, doc = join(port, STATION, auth, EMU_SSID, EMU_PSK, timeout=15)
    assert status == 202, (status, doc)
    n = doc["join"]
    samples, took = wait_outcome(port, STATION, n)
    assert samples[-1][1] == {"join": n, "state": "joined"}, samples[-1]
    status, system = api(port, STATION, "GET", SYSTEM, auth=auth)
    unit["bodies"].append(json.dumps(system))
    assert (status, system["wifi_ssid"], system["wifi_psk_set"]) == (200, EMU_SSID, True), system
    assert EMU_PSK not in json.dumps(system)
    time.sleep(25)
    text = _log(unit)
    assert text.count(BANNER) == banners, "a restart followed a join through the station"
    assert "wifi: setup restart due" not in text[text.rfind(f"join {n} started"):], "a restart was scheduled"
    assert _info_station(port) is not None
    print(f"join through the station: joined after {took:.1f} s, no restart in 25 s")


def _info_station(port: int):
    return info(port, STATION)["network"]["station"]


def test_scenario_wrong_password_through_the_station(unit, workdir):
    """Spec "Wrong password through the station" (I8, F33): the outcome is `failed` `wrong_password` in about 21 s (inside
    the 30 s bound), the station is back on `myssid` with its address, the `nvs` partition is byte for byte what
    it was before the join (nothing written), and no restart came."""
    port, auth = unit["port"], unit["auth"]
    before = dump_nvs(unit["emu"], workdir / "before.nvs")
    banners = _log(unit).count(BANNER)
    status, doc = join(port, STATION, auth, EMU_SSID, WRONG_PSK, timeout=15)
    assert status == 202, (status, doc)
    n = doc["join"]
    unit["bodies"].append(json.dumps(doc))
    samples, took = wait_outcome(port, STATION, n)
    assert samples[-1][1] == {"join": n, "state": "failed", "reason": "wrong_password"}, samples[-1]
    text = _log(unit)
    started = line_ms(text, rf"join {n} started through the station")
    failed = line_ms(text, rf"join {n} failed: WrongPassword", started)
    # The device's clock: the host's polls time out while the station is cut (6 s each), so `took` is coarse.
    assert 1000 + 19_000 <= failed - started <= 30_000 + 1000 + 1000, f"the verdict came {failed - started} ms after the take"
    station = wait_until(lambda: _info_station(port), timeout_s=40, what="the station back on its network")
    assert station["ssid"] == EMU_SSID and station["ipv4"] == STATION, station
    after = dump_nvs(unit["emu"], workdir / "after.nvs")
    assert after == before, "the nvs partition changed during a failed join"
    status, system = api(port, STATION, "GET", SYSTEM, auth=auth)
    assert (status, system["wifi_ssid"], system["wifi_psk_set"]) == (200, EMU_SSID, True), system
    time.sleep(12)
    assert _log(unit).count(BANNER) == banners, "a restart followed a failed join"
    print(f"wrong password through the station: wrong_password {failed - started} ms after the take (device; host saw it "
          f"after {took:.1f} s), nvs unchanged ({len(after)} B)")


def test_scenario_passwords_stay_out_of_the_console_through_the_station(unit):
    secrets = {"wrong password": WRONG_PSK, "esp-emu password": EMU_PSK}
    haystacks = {"responses": "\n".join(unit["bodies"]), "console": _console(_log(unit))}
    found = scan_for_secrets(haystacks, secrets)
    assert not found, found
    assert re.search(r"wifi: join \d+ started through the station", haystacks["console"]), "the scan was vacuous"
