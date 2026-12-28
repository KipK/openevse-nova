"""L2: a restart requested earlier than the timed one, and an Off sent just before the timed restart (change
m1-setup-network, task 4.4; design D6, I11, I18, S1, S9; specs `network` "Nova restarts after a join made on the access
point" scenario "Restart requested earlier", "Restarts made without a user wait for pending writes" scenario "Off just
before the timed restart"). "Nobody finishes the setup" is in `test_wifi_join_station.py` (its first phase).

`/debug/join-restart-delay` (task 3.5) changes only the restarts armed after it is set: a join that already
succeeded keeps its deadline, so it is set before the join in both tests.

1. "Restart requested earlier": the unit joins `myssid` over its access point with the delay at 15 s, the installer
   asks for a restart 3 s later (`POST installer/restart`), and Nova restarts once: the console has one more banner,
   still one 40 s later (the timed deadline, in RAM, died with the first boot, so there is nothing that could fire).
2. "Off just before the timed restart" (I18, S1, safety review 0.9): a charge runs on the simulator, the delay is 10 s,
   the unit joins, `/debug/config-delay` is set to 25,000 ms right after the join and mode Off is sent about 1 s before
   the deadline. The `config` task sleeps the delay before each observation, in cycles whose phase a test cannot see:
   with 10,000 ms the Off could be observed and stored within the 10 s cut of `restart::request()`, and the test
   could not tell that restart from the patient one. With 25,000 ms the Off is stored 15 s after the deadline, far
   above the cut, by construction. The unattended restart waits for the Off to be stored (`restart: configuration
   settled after N ms`, N above 10,000), the unit boots in mode Off, Nova sends no `$FE`, and the first `$SC n V` after
   the restart's `$GV` resync is at most the last `$SC n V` Nova sent before the restart.

L2 evidence only (esp-emu, the simulated controller behind nova-rapi-relay). Switched on by NOVA_L2_HTTP=1 and
NOVA_L2_CONTROL=1 (the second test also NOVA_L2_AUGMENT=1), esp32s3 only. Logs in `artifacts/setup-restart/`.
"""
import http.client
import json
import os
import re
import time

import pytest

from join_support import BANNER, JSON_CT, EMU_PSK, EMU_SSID, api, info, join, line_ms, login, stats, wait_outcome, workdir_for
from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import AP_ADDRESS, DEFAULT_AP_PSK, STATION, Emu, _info_ok, chip, image, wait_until  # noqa: F401
from test_reset import CHARGE_WAIT_S, chain_unit
from test_smoke_chain import _relay_events

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")


# Above 20 s: the Off must come 10 s after the deadline. Under 30 s: the meter save that the restart then asks for waits
# the delay once more, and both must fit in the 60 s of an unattended restart.
CONFIG_DELAY_MS = 25_000
_TX = re.compile(r"rapi: \d+ TX [$~]([^\\^]*?)(?: :[0-9A-F]{2})?\^")
_TX_SC = re.compile(r"rapi: \d+ TX [$~]SC (\d+) V")


def _set_delay(port: int, host: str, seconds: int) -> None:
    status, doc = api(port, host, "POST", "/debug/join-restart-delay", {"s": seconds})
    assert (status, doc) == (200, {"join_restart_delay_s": seconds}), (status, doc)


def test_scenario_restart_requested_earlier(image, chip):
    """Spec "Restart requested earlier": the installer requests a restart 3 s after a successful join made on the
    access point (the timed one is due at 15 s): Nova restarts once, and no second restart follows."""
    workdir = workdir_for("setup-restart/earlier")
    nvs = nova_nvs_image(workdir, "ap", [])
    flash = copy_with_nvs(image, workdir, "ap", nvs)
    emu = Emu(chip, flash, workdir / "ap.log", ap_password=DEFAULT_AP_PSK, timeout_s=400)
    log = lambda: emu.log.read_text(errors="replace")  # noqa: E731
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        auth = login(emu.port, AP_ADDRESS)
        _set_delay(emu.port, AP_ADDRESS, 15)
        status, doc = join(emu.port, AP_ADDRESS, auth, EMU_SSID, EMU_PSK)
        assert status == 202, (status, doc)
        wait_outcome(emu.port, AP_ADDRESS, doc["join"])
        joined_ms = line_ms(log(), rf"join {doc['join']} joined and stored")
        banners = log().count(BANNER)
        time.sleep(3)
        status, _ = api(emu.port, AP_ADDRESS, "POST", "/api/v1/installer/restart", {}, auth)
        assert status == 202, status
        wait_until(lambda: log().count(BANNER) > banners, timeout_s=60, what="the requested restart", step_s=0.5)
        first_boot = log()[:log().rfind(BANNER)]
        assert "wifi: setup restart due" not in first_boot, "the timed restart was due before the requested one ran"
        # Past the moment the timed restart would have come (15 s after the join), and then some.
        time.sleep(40)
        text = log()
        print(f"restart requested earlier: join at {joined_ms} ms, banners {banners} -> {text.count(BANNER)} after 40 s")
        assert text.count(BANNER) == banners + 1, f"{text.count(BANNER) - banners} restarts, expected exactly 1"
        assert "wifi: setup restart due" not in text
        assert info(emu.port, STATION)["network"]["station"]["ssid"] == EMU_SSID
    finally:
        emu.stop()


def _cmds(unit, start: int) -> list[tuple[int, str]]:
    text = unit["relay_log"].read_text(errors="replace")[start:]
    return [(ms, body) for kind, ms, body in _relay_events(text) if kind == "cmd"]


def _send_off_before(port: int, host: str, due_ms: int) -> tuple[int, int, dict]:
    """(device ms of the last `/debug/stats` read before the send, status, document) of `POST commands/mode off`, sent
    on the first keep-alive poll that reads the device clock at or past `due_ms - 1000`. The connection is polled
    every 300 ms (the guest closes an idle one after 1 s), so the Off leaves within about 300 ms of that moment and
    on a connection that is already open."""
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=40)

    def request(method: str, path: str, body: dict | None = None) -> tuple[int, dict]:
        raw = b"" if body is None else json.dumps(body).encode()
        headers = {"Host": host, **(JSON_CT if body is not None else {})}
        for attempt in range(3):  # a lost first SYN or a connection the guest closed
            try:
                conn.request(method, path, body=raw or None, headers=headers)
                response = conn.getresponse()
                return response.status, json.loads(response.read() or b"{}")
            except (OSError, http.client.HTTPException):
                conn.close()
                assert attempt < 2, f"{method} {path} failed three times"
        raise AssertionError("unreachable")

    while True:
        status, doc = request("GET", "/debug/stats")
        assert status == 200, (status, doc)
        uptime = doc["uptime_ms"]
        assert uptime < due_ms - 200, f"the deadline is {due_ms - uptime} ms away: too late to send the Off"
        if uptime >= due_ms - 1000:
            status, doc = request("POST", "/api/v1/commands/mode", {"mode": "off"})
            conn.close()
            return uptime, status, doc
        time.sleep(0.3)


def test_scenario_off_just_before_the_timed_restart(image):
    """Spec "Off just before the timed restart" (I18, safety review 0.9 S1): see the module doc."""
    workdir = workdir_for("setup-restart/off")
    with chain_unit(image, workdir, emu_timeout="900s", access_point=True) as unit:
        port, host, auth = unit["port"], unit["host"], unit["auth"]
        log = lambda: unit["emu_log"].read_text(errors="replace")  # noqa: E731
        wait_until(lambda: api(port, host, "GET", "/api/v1/state")[1]["status"]["kind"] == "charging",
                   timeout_s=CHARGE_WAIT_S, what="the charge to start", step_s=2)
        _set_delay(port, host, 10)
        status, doc = join(port, host, auth, EMU_SSID, EMU_PSK)
        assert status == 202, (status, doc)
        n = doc["join"]
        samples, _ = wait_outcome(port, host, n)
        assert samples[-1][1] == {"join": n, "state": "joined"}, samples[-1]
        joined_ms = line_ms(log(), rf"join {n} joined and stored")
        due_ms = joined_ms + 10_000
        # Set right after the join, so the join's own store is not slowed. The `config` task waits the delay before
        # each observation, a wait that began before the Off and ends 25 s after the join: the Off is stored only
        # then, 15 s after the deadline, far above the 10 s of `restart::request()` (a 10 s delay has a
        # phase the test cannot see: the Off could land at the end of a wait that began before it).
        status, doc = api(port, host, "POST", "/debug/config-delay", {"ms": CONFIG_DELAY_MS})
        assert status == 200, (status, doc)
        relay_from = len(unit["relay_log"].read_text(errors="replace"))
        banners = log().count(BANNER)
        # The device's clock decides the moment: Off about 1 s before the deadline, sent on a warmed keep-alive
        # connection (a fresh connection through esp-emu's forward can lose its first SYN and cost a second).
        sent_at, status, doc = _send_off_before(port, host, due_ms)
        assert status in (200, 504), (status, doc)  # 504 `stored_apply_pending` is an Off applied, store pending
        print(f"Off sent at device {sent_at} ms ({due_ms - sent_at} ms before the deadline), answer {status}")
        assert 200 <= due_ms - sent_at <= 1500, f"the Off was sent {due_ms - sent_at} ms before the deadline"
        wait_until(lambda: log().count(BANNER) > banners, timeout_s=90, what="the unattended restart", step_s=0.5)
        before_restart = log()[:log().rfind(BANNER)]
        due_line = line_ms(before_restart, r"wifi: setup restart due", joined_ms)
        settled = re.search(r"restart: configuration settled after (\d+) ms", before_restart[before_restart.rfind("restart: unattended"):])
        assert settled, "the restart did not report a settled configuration:\n" + before_restart[-1500:]
        waited = int(settled.group(1))
        stored_line = re.search(r"^\s*(\d+) INFO +\S+: config: UserStored", before_restart[before_restart.rfind("wifi: setup restart due"):], re.M)
        print(f"deadline {due_line - joined_ms} ms after the join, restart waited {waited} ms for the configuration, "
              f"Off stored at device {stored_line and stored_line.group(1)} ms")
        assert 10_000 < waited < 60_000, f"the restart waited {waited} ms: the 10 s cut of `request()` or the 60 s cap"
        assert stored_line and int(stored_line.group(1)) > due_ms + 10_000, (
            "the Off was stored within the 10 s of `restart::request()`: the test would not tell the two restarts apart")
        assert "not settled" not in before_restart, "the restart gave up waiting"

        # After the restart: the unit is on the station, in mode Off.
        wait_until(lambda: (lambda d: d["network"]["station"] or None)(info(port, STATION)), timeout_s=90,
                   what="the station after the restart")
        state = wait_until(lambda: (lambda r: r[1] if r[0] == 200 else None)(api(port, STATION, "GET", "/api/v1/state")),
                           timeout_s=60, what="the state after the restart")
        assert state["mode"] == "off", f"the unit came back in mode {state['mode']}: the Off was lost"
        time.sleep(15)  # a few link periods after the resync
        cmds = _cmds(unit, relay_from)
        bodies = [b for _, b in cmds]
        print(f"Nova's commands from just before the Off to the end: {bodies}")
        assert "FE" not in bodies, f"a resume `$FE` after the Off: {bodies}"
        assert "FS" in bodies, "the Off never reached the controller"
        # Nova's own console (`rapi: <ms> TX $...`) carries the banner, so the restart splits it exactly; the relay's
        # clock is not the device's.
        emu_text = log()
        boot = emu_text.rfind(BANNER)
        before_sc = [int(m.group(1)) for m in _TX_SC.finditer(emu_text[:boot])]
        after = [m.group(1) for m in _TX.finditer(emu_text[boot:])]
        assert "GV" in after, f"no `$GV` after the restart: {after}"
        after_gv = after[after.index("GV"):]
        first_sc = next((b for b in after_gv if re.fullmatch(r"SC \d+ V", b)), None)
        print(f"last `$SC` before the restart: {before_sc[-1:]}, first `$SC` after the restart's resync: {first_sc}")
        assert before_sc, "Nova sent no `$SC` before the restart: nothing to compare with"
        assert first_sc is not None, f"no `$SC` after the restart's `$GV`: {after_gv}"
        assert int(first_sc.split()[1]) <= before_sc[-1], (first_sc, before_sc[-1], after_gv)
