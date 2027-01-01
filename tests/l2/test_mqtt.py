"""L2: the MQTT client of firmware/esp32 on the full chain (change m2-mqtt-client, group 6; specs `mqtt` and `local-api`
"Installer MQTT resource ...", design D3, D4, D5, D8, A23, A27), on `test_reset.chain_unit` (esp-emu with the `test`
image, nova-rapi-relay `--augment`, the OpenEVSE_Emulator simulator, a vehicle charging at 16 A) and a Mosquitto broker
on the host (`mqtt_support.Broker`, a container pinned by digest). The unit reaches the broker at the gateway
`10.0.2.1`; every test that changes the broker has its own container, so retained messages never leak between tests.

- 6.2 `test_scenario_provisioned_unit_connects_and_is_available`, `test_scenario_state_topics_at_the_bounded_rate`,
  `test_scenario_nova_loses_power` (the last will after a chip reset held in reset, under MQTT 5): "Connected", "Fast-changing
  current", "Nova loses power". The unit boots with the MQTT record of an `nvs` fixture (`nova-nvs provision --mqtt-*`).
- 6.3 `test_scenario_broker_restarted`, `test_scenario_broker_changed`, `test_scenario_wrong_password` (MQTT 5 and 3.1.1),
  `test_scenario_station_link_cut`, `test_scenario_topic_moved`, `test_scenario_broker_set_to_mqtt_3_1_1` (connect, the will,
  a retained replay dropped, a live value kept).
- 6.4 `test_scenario_readings`, `test_scenario_oversized_packet_under_mqtt_3_1_1` (the session ends, Nova reconnects) and
  `test_scenario_oversized_packet_is_counted_under_mqtt_3_1_1` (the count),
  `test_scenario_oversized_message_under_mqtt_5`, `test_scenario_restart_empties_the_readings`: read back through `GET
  /api/v1/installer/measurements`; `test_scenario_six_values_arrive_under_their_names` (m2-measurements-page INV2).
- 10.11 (option "use retained values", design D11) `test_scenario_readings` (option off, named: the retained seed is dropped
  and counted, "Retained value at subscription"), `test_scenario_retained_value_allowed` (MQTT 5 and 3.1.1: "Retained value
  allowed" and "Live value clears the mark") and `test_scenario_option_turned_on` ("Option turned on": from the PUT's 200 on,
  every read shows the reading absent or marked retained, never the old live value). "Retained after a live value in the
  same session" (I13) stays L1: the broker sends a retained replay at the subscription, so a retained message cannot be
  placed after a live one of the same session here.
- m2-grid-voltage 3.2 `test_scenario_measured_voltage_follows_the_mqtt_reading` (grid-measurement "Live reading", "Payload
  error after a usable reading", "Out-of-range value" after a usable reading, "MQTT settings changed", "MQTT disabled",
  "Retained replay ignored") and 3.2b `test_scenario_controller_follows_the_voltage_and_a_lost_reboot_is_seen` (rapi-link
  "The controller voltage follows the effective voltage", "Reboot after a voltage change"; the relay's `reboot nolock no-ab`).
- 6.6 `test_scenario_ten_minutes_of_readings` (a manual soak, `NOVA_L2_SOAK=1`). In CI, no store and no `nvs` erase
  under traffic is `test_shedding.py` `test_scenario_a_whole_charge_at_the_limit`, and across a broker restart
  `test_scenario_broker_restarted`.
- Final safety review: `test_scenario_settings_change_cuts_a_pending_connect` (N1: a settings change during CONNECT cuts
  the attempt at once) and `test_scenario_main_stack_after_connect_and_settings_put` (S1: main stack ≤ 24,576 B).

Oracles. The unit: `GET installer/mqtt` (state, last error, dropped counts) and `GET installer/measurements`
(readings with `age_ms`), the console's
`mqtt: <state>` lines (device milliseconds, the only view while the station link is down) and `config: store` lines.
The broker: `mosquitto_sub` inside its container (message, retain flag, host receive time) and its own log (protocol
`(p5, ...)` or `(p4, ...)` of each connection, `Client X [addr] disconnected.` after a DISCONNECT, `Client X [addr] disconnected:
<reason>.` when the socket just closes).

Durations are device time. esp-emu's guest clock does not always run at the host's: `_Pace` reads the guest's `uptime_ms`
at the start and the end of a window, and a window whose ratio of guest to host seconds is outside 0.8 to 1.25 fails
with that figure instead of a bound that the host clock cannot judge.

L2 evidence only: esp-emu's network and clock, a simulated controller, Mosquitto 2.1.4 in Docker. Hardware, a real
router and Home Assistant's Mosquitto are L3 (group 9). Switched on by NOVA_L2_MQTT=1 (ci-run.sh sets it with
NOVA_L2_HTTP, NOVA_L2_CONTROL and NOVA_L2_AUGMENT), esp32s3 only. Logs in `artifacts/mqtt/`, figures in
`artifacts/mqtt/figures.txt`.
"""
import contextlib
import json
import os
import re
import shutil
import threading
import time
from pathlib import Path

import pytest

from console_support import api, emu_log, pytest_missing, stats, try_state
from join_support import EMU_PSK, EMU_SSID, JOIN, line_ms
from margins import EMU_SLACK_S
from mqtt_support import (BASE, GATEWAY, QUANTITIES, STACK_BOUND, TOPICS, Broker, Feeder, get, hold_in_reset_until_will,
                          main_stack_high_water, measurements, nvs_args, put, readings_of, release_reset, settings,
                          states_in_log, status_of,
                          wait_reading, wait_state)
from test_http import http_request, wait_until
from test_reset import BANNER, CHARGE_WAIT_S, REBOOT_WAIT_S, RESTART, chain_unit
from test_smoke_chain import _control
from console_support import wait_kind

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_MQTT") != "1", reason="NOVA_L2_MQTT not set"),
]

AVAILABILITY = f"{BASE}/availability"
NUMERIC = ("current_ma", "power_w", "session_wh", "total_wh")
WILL_BOUND_S = 60  # spec "Nova loses power"
PACE_RANGE = (0.8, 1.25)  # guest seconds per host second; outside it a host-clock reading of a device duration proves nothing
POWER, L1, L2, L3, VOLT = (TOPICS[k] for k in ("grid_power_topic", "grid_current_l1_topic", "grid_current_l2_topic",
                                                 "grid_current_l3_topic", "grid_voltage_topic"))


def _image() -> Path:
    return Path(os.environ.get("NOVA_L2_IMAGE", ""))


def _artifacts(name: str = "") -> Path:
    return Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / "mqtt" / name


def _figures(name: str, figures: dict) -> None:
    line = f"6.x {name}: {json.dumps(figures, sort_keys=True)}"
    print(line)
    _artifacts().mkdir(parents=True, exist_ok=True)
    with (_artifacts() / "figures.txt").open("a") as f:
        f.write(line + "\n")


class _Pace:
    """Guest seconds per host second over a window, from the guest's `uptime_ms`: the bounds of the spec are device time,
    the broker's log and `mosquitto_sub` stamp host time. `device(host_s)` converts a host duration of the window."""

    def __init__(self, unit):
        self.unit = unit
        self.host, self.guest_ms = time.monotonic(), stats(unit)["uptime_ms"]
        self.ratio = 1.0

    def stop(self) -> "_Pace":
        host, guest_ms = time.monotonic() - self.host, stats(self.unit)["uptime_ms"] - self.guest_ms
        self.ratio = guest_ms / 1000 / host
        assert PACE_RANGE[0] <= self.ratio <= PACE_RANGE[1], \
            f"esp-emu ran at {self.ratio:.2f} guest s per host s over {host:.0f} s: the timing bounds of this test do not apply"
        return self

    def device(self, host_s: float) -> float:
        return host_s * self.ratio


@pytest.fixture(scope="module")
def chain():
    """A charging, claimed unit whose `nvs` holds an enabled MQTT record for the broker `home` (anonymous, MQTT 5), with
    an observer `sub` on `<base>/#` that was subscribed before the unit started."""
    if shutil.which("docker") is None:
        pytest_missing("docker not on PATH")
    _artifacts().mkdir(parents=True, exist_ok=True)
    with Broker() as home, home.subscribe(f"{BASE}/#") as sub:
        args, secrets = nvs_args(home)
        with chain_unit(_image(), _artifacts("chain"), emu_timeout="14400s", nvs_args=tuple(args),
                        secrets=secrets or None) as unit:
            unit.update(broker=home, sub=sub)
            yield unit


@contextlib.contextmanager
def _connected(unit, *, auth: bool = False, protocol: str = "5", pre=None, **over):
    """A fresh broker, an observer on `<base>/#`, and the unit stored with settings for it and connected. `pre(broker)`
    runs before the unit is pointed at it (retained seeds)."""
    with Broker(auth=auth) as broker:
        if pre:
            pre(broker)
        with broker.subscribe(f"{BASE}/#") as sub:
            put(unit, settings(broker, protocol=protocol, **over))
            # `online` first: right after the PUT the status may still show the old session's `connected`. It goes out
            # after the SUBSCRIBEs and the first values of the new session.
            sub.wait(AVAILABILITY, "online", timeout_s=60)
            wait_state(unit, "connected", 20)
            yield broker, sub


def _wait_online(broker: Broker) -> None:
    """The retained availability is `online`: it goes out after the first values of a session, at most 10 s after its
    subscriptions."""
    wait_until(lambda: broker.retained(AVAILABILITY, wait_s=0.5) == "online", timeout_s=20, what="`online` retained",
               step_s=0.5)


def _restarts(unit) -> int:
    return emu_log(unit).count(BANNER)


def _kind(unit) -> str | None:
    s = try_state(unit)
    return s["status"]["kind"] if s else None


def _reading(unit, key: str):
    return readings_of(unit)[key]


def _after_boot(unit, banners: int) -> None:
    """The unit restarted (a new banner) and answers HTTP again."""
    wait_until(lambda: _restarts(unit) > banners, timeout_s=REBOOT_WAIT_S + 150, what="the chip to restart", step_s=0.5)
    wait_until(lambda: try_state(unit), timeout_s=REBOOT_WAIT_S, what="the unit to answer again", step_s=1)


def _on_home(unit) -> None:
    """The unit is stored for the broker `home` and connected to it, whatever the tests before left: the tests that read
    `home` or the observer `sub` call it first, so each one passes alone, in any order or after a failed one."""
    home, sub = unit["broker"], unit["sub"]
    want, doc = settings(home), {**get(unit), **measurements(unit)}
    if (all(doc[k] == want[k] for k in ("enabled", "host", "port", "protocol", "client_id", "user", "base_topic", *TOPICS))
            and not doc["password_set"] and doc["use_retained"] is False):
        wait_state(unit, "connected", 90)
        return
    mark = sub.mark()
    put(unit, want)
    sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=90)  # the new session (`_connected`)
    wait_state(unit, "connected", 30)


def _dropped_retained(unit, expected: int) -> dict:
    """The status once `dropped.retained` is `expected`: the count moves a moment after the session is up."""
    return wait_until(lambda: (st := status_of(unit))["dropped"]["retained"] == expected and st, timeout_s=15,
                      what=f"dropped.retained = {expected}", step_s=0.3)


# ---- 6.2 ---------------------------------------------------------------------------------------------------------

def test_scenario_provisioned_unit_connects_and_is_available(chain):
    """Spec "Nova connects to the configured broker" and "Connected": the unit boots with the stored MQTT record, MQTT 5
    with a clean session and a 30 s keepalive (the broker's log: `as nova-l2 (p5, c1, k30)`), `<base>/availability`
    holds `online` retained for a subscriber that comes later, `<base>/status` holds the status kind retained, and no
    other topic is retained. The settings read back as stored, with no password."""
    unit, home = chain, chain["broker"]
    wait_state(unit, "connected", 90)
    doc = get(unit)
    assert (doc["enabled"], doc["host"], doc["port"], doc["protocol"], doc["client_id"], doc["user"], doc["password_set"],
            doc["base_topic"]) == (True, GATEWAY, home.port, "5", "nova-l2", "", False, BASE), doc
    doc = measurements(unit)
    assert doc["grid_power_topic"] == POWER and doc["grid_voltage_topic"] == VOLT, doc
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
    _wait_online(home)  # `online` follows the first round of values, after `connected`
    wait_until(lambda: home.retained(f"{BASE}/status") == "charging", timeout_s=30, what="the retained status", step_s=0.5)
    with home.subscribe(f"{BASE}/#") as late:
        time.sleep(2)
        assert {m.topic for m in late.since() if m.retain} == {AVAILABILITY, f"{BASE}/status"}, late.since()
    ours = [line for _, line in home.connections() if " as nova-l2 " in line]
    assert ours and "(p5, c1, k30)" in ours[-1], ours


def test_scenario_state_topics_at_the_bounded_rate(chain):
    """Spec "Nova publishes its state at a bounded rate", "Fast-changing current": over 130 s of a charge no numeric
    topic is published twice within 5 s (4.5 s, the delivery jitter taken off, all in device time: the host's gaps scaled by
    the guest's pace, which must be 0.8 to 1.25), no payload is anything but a decimal integer, none
    is retained (a subscriber that arrives afterwards is replayed none), `session_wh` (which moves every second at 16 A) is published between 8 and 13 times in 60 s, and a
    value that does not change is published again by 68 s at the latest (the 60 s refresh; `status`, constant while charging, not
    before 55 s). The figures go to
    `figures.txt`."""
    unit, sub = chain, chain["sub"]
    _on_home(unit)
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge to start")
    mark = sub.mark()
    start, pace = time.monotonic(), _Pace(unit)
    time.sleep(130)
    pace.stop()
    figures: dict = {"guest_s_per_host_s": round(pace.ratio, 3)}
    for name in (*NUMERIC, "status"):
        got = sub.since(mark, f"{BASE}/{name}")
        times = [m.at for m in got]
        gaps = [pace.device(b - a) for a, b in zip(times, times[1:])]  # device seconds
        figures[name] = {"count": len(got), "min_gap_s": round(min(gaps), 2) if gaps else None,
                         "max_gap_s": round(max(gaps), 2) if gaps else None, "values": sorted({m.payload for m in got})[:4]}
        assert len(got) >= 2, (name, got)
        if name != "status":
            assert all(re.fullmatch(r"-?\d+", m.payload) for m in got), (name, got)
        assert min(gaps) >= 4.5, f"{name} published twice within 4.5 device s (5 s less the delivery jitter): {gaps}"
        assert max(gaps) <= 68, f"{name} not refreshed within 68 device s: {gaps}"
        if name == "status":  # constant while charging: only the 60 s refresh publishes it again
            assert min(gaps) >= 55, f"status refreshed after {min(gaps):.1f} device s, not the 60 s refresh: {gaps}"
    in_minute = [m for m in sub.since(mark, f"{BASE}/session_wh") if pace.device(m.at - start) <= 60]
    figures["session_wh_first_60s"] = len(in_minute)
    _figures("bounded rate", figures)
    # Retained is checked where it can be seen: a subscriber that arrives now is replayed the retained messages with the flag
    # set; a live message reaches the observer unflagged whatever the publisher did.
    for name in NUMERIC:
        assert chain["broker"].retained(f"{BASE}/{name}", wait_s=1.0) is None, f"{name} is retained"
    assert 8 <= len(in_minute) <= 13, f"session_wh published {len(in_minute)} times in 60 s"
    assert all(m.payload == "charging" for m in sub.since(mark, f"{BASE}/status")), figures["status"]


def test_scenario_quiet_session_stays_up(chain):
    """Spec "Connected" over a quiet minute (L3 finding of 2026-12-20): with the charge Off nothing changes, so Nova
    publishes only the 60 s refresh and a PINGREQ 25 s after its last packet, and the broker sends nothing else. The
    session stays up for 75 device s: no new connection, no `offline`, and the broker logs Nova's PINGREQs (the socket
    used to abort after 20 s without a packet from the broker, before minimq's first ping)."""
    unit = chain
    try:
        status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"}, session=True, timeout=60)
        assert status == 200, (status, doc)
        wait_until(lambda: try_state(unit) and try_state(unit)["status"]["kind"] != "charging", timeout_s=60,
                   what="the charge to stop", step_s=1)
        with Broker(config_extra="log_type debug") as broker, broker.subscribe(f"{BASE}/#") as sub:
            put(unit, settings(broker))
            wait_state(unit, "connected", 60)
            sub.wait(AVAILABILITY, "online", timeout_s=20)
            time.sleep(10)  # the publications of the new connection and of the Off are out
            mark, before = sub.mark(), len(broker.connections())
            pace = _Pace(unit)
            time.sleep(75)
            pace.stop()
            st = status_of(unit)
            assert len(broker.connections()) == before, broker.connections()[-3:]
            assert not [m for m in sub.since(mark, AVAILABILITY) if m.payload == "offline"], "the session was lost"
            assert st["state"] == "connected" and st["connected_for_ms"] >= 80_000, st
            assert broker.log_lines("PINGREQ"), "no PINGREQ in the broker log: the session was not quiet"
            _figures("quiet session", {"guest_s_per_host_s": round(pace.ratio, 3),
                                       "pingreq": len(broker.log_lines("PINGREQ"))})
    finally:
        status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": "normal"}, session=True, timeout=60)
        assert status == 200, (status, doc)


def test_scenario_nova_loses_power(chain):
    """Spec "Nova loses power", under MQTT 5: the chip is held in reset (`en low`: no FIN, no DISCONNECT), the broker
    publishes `offline` on `<base>/availability` within 60 s, and it is the retained value for a new subscriber. The
    chip then boots, reconnects and `online` is back."""
    unit, home, sub = chain, chain["broker"], chain["sub"]
    _on_home(unit)
    banners = _restarts(unit)
    try:
        seconds = hold_in_reset_until_will(unit, sub)  # host seconds, in reset: the guest's clock is stopped, so no pace applies
        _figures("will after a chip reset (MQTT 5)", {"seconds": round(seconds, 1)})
        assert seconds <= WILL_BOUND_S, f"the will came {seconds:.0f} s after the reset"
        assert home.retained(AVAILABILITY) == "offline"
    finally:  # a failed check must not leave the chip in reset for the tests that follow
        mark = sub.mark()
        release_reset(unit)
    _after_boot(unit, banners)
    wait_state(unit, "connected", 120)
    sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=30)
    assert home.retained(AVAILABILITY) == "online"
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the chip reset")


# ---- 6.3 ---------------------------------------------------------------------------------------------------------

def test_scenario_broker_restarted(chain):
    """Spec "Broker restarted": the broker stops for 30 s and starts again while Nova is connected; Nova reconnects within
    60 s of its return, without a restart (no new banner, the uptime keeps rising), the charge goes on, the
    reading received before the outage is kept with an age that covers it, and a new message is received. From the
    session on, no record is stored (but the energy meter's own) and `nvs` is not erased."""
    unit = chain
    with _connected(unit) as (broker, _):
        broker.publish(POWER, "1500")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_500_000)
        time.sleep(10)  # the PUT's own store has ended
        stores, erases = len(_STORES.findall(emu_log(unit))), _nvs_erases(unit)
        banners, up_stop = _restarts(unit), stats(unit)["uptime_ms"]
        broker.stop()
        t0 = time.monotonic()
        down = wait_until(lambda: (s := status_of(unit))["state"] != "connected" and s, timeout_s=30,
                          what="the session to end", step_s=0.3)
        lost_after = time.monotonic() - t0
        assert down["state"] in ("backoff", "connecting"), down
        time.sleep(max(0.0, 30 - (time.monotonic() - t0)))
        broker.resume()
        up_back = stats(unit)["uptime_ms"]
        wait_state(unit, "connected", 90)
        up_connected = stats(unit)["uptime_ms"]
        reconnected = (up_connected - up_back) / 1000  # device seconds: the guest's own uptime
        outage = (up_back - up_stop) / 1000
        _figures("broker restarted", {"lost_after_host_s": round(lost_after, 1), "outage_device_s": round(outage, 1),
                                      "reconnected_after_return_device_s": round(reconnected, 1), "spec_s": 60})
        assert outage >= 25, f"the outage lasted {outage:.1f} device s, not about 30"
        assert reconnected <= 60 + EMU_SLACK_S, f"Nova reconnected {reconnected:.1f} device s after the broker's return"
        _wait_online(broker)
        kept = _reading(unit, "grid_power")
        # The message came before `up_stop` and the read came after `up_back`: the age covers the outage, in device time.
        assert kept and kept["value_milli"] == 1_500_000 and kept["age_ms"] >= up_back - up_stop, (kept, up_stop, up_back)
        broker.publish(POWER, "1600")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_600_000)
        assert _restarts(unit) == banners, "the unit restarted"
        assert stats(unit)["uptime_ms"] > up_back
        assert _kind(unit) == "charging"
        assert set(_STORES.findall(emu_log(unit))[stores:]) <= {"Energy"}, _STORES.findall(emu_log(unit))[stores:]
        assert _nvs_erases(unit) == erases


def test_scenario_broker_changed(chain):
    """Spec "Disabled while connected" and "Connected", for a broker change: another broker is stored while connected; the
    old broker gets `offline` retained on the old base topic within one second of the change (3 s on the host's clock,
    which includes the store, plus the emulator's margin) and a normal DISCONNECT (its log says `Client nova-l2 [addr] disconnected.`; a socket that just closed would read
    `disconnected: connection closed by client.`), so
    no will is sent; the new broker gets the session and `online`."""
    unit = chain
    with _connected(unit) as (old, old_sub), Broker() as new:
        with new.subscribe(f"{BASE}/#") as new_sub:
            mark = old_sub.mark()
            put(unit, settings(new))
            changed = time.monotonic()
            got = old_sub.wait(AVAILABILITY, "offline", mark=mark, timeout_s=10)
            took = got.at - changed
            _figures("broker changed", {"offline_after_put_s": round(took, 2)})
            assert took <= 3.0 + EMU_SLACK_S, f"`offline` came {took:.1f} s after the PUT returned"
            wait_state(unit, "connected", 30)
            new_sub.wait(AVAILABILITY, "online", timeout_s=20)
        assert old.retained(AVAILABILITY) == "offline"
        lines = [line for _, line in old.log_lines("nova-l2")]
        assert any(line.rstrip().endswith("disconnected.") for line in lines), lines[-4:]
        assert not any("disconnected:" in line for line in lines), f"the session was closed without a DISCONNECT: {lines[-4:]}"
        assert new.retained(AVAILABILITY) == "online"


@pytest.mark.parametrize("protocol", ["5", "3.1.1"])
def test_scenario_wrong_password(chain, protocol):
    """Spec "Wrong password" under MQTT 5 and 3.1.1: the broker refuses the connection as not authorised and the status
    shows `refused_auth`. Under MQTT 5, the next attempt comes no sooner than 60 s after the first (59 to 70 device s
    here: the broker's two refusals, host stamps scaled by the guest's pace); the wait does not depend on the protocol
    (`crates/api/src/mqtt/reconnect.rs`). The right password stored after it connects at once."""
    unit = chain
    with Broker(auth=True) as broker:
        pace = _Pace(unit)
        put(unit, settings(broker, protocol=protocol, password="wrong-Pw-0"))
        wait_until(lambda: (s := status_of(unit))["state"] == "backoff" and s["last_error"] == "refused_auth" and s,
                   timeout_s=30, what="backoff after refused_auth", step_s=0.3)
        if protocol == "5":
            refused = wait_until(lambda: (r := [t for t, _ in broker.log_lines("not authorised")]) and len(r) >= 2 and r,
                                 timeout_s=100, what="two refused attempts", step_s=2)
            pace.stop()
            gap = pace.device(refused[1] - refused[0])
            _figures("wrong password MQTT 5", {"gap_between_attempts_device_s": round(gap, 1), "pace": round(pace.ratio, 3)})
            assert 59 <= gap <= 70, f"the attempts came {gap:.1f} device s apart: {refused}"
            assert status_of(unit)["last_error"] == "refused_auth"
        put(unit, settings(broker, protocol=protocol))
        wait_state(unit, "connected", 30)
        ours = [line for _, line in broker.connections() if " as nova-l2 " in line]
        assert ours and f"(p{5 if protocol == '5' else 4}, " in ours[-1], ours


def test_scenario_station_link_cut(chain):
    """Spec "Station network lost": the station leaves its network and comes back (a join of esp-emu's own network
    through the station: the link goes down after the 1 s grace and up again; esp-emu has no control to drop its access
    point, so this is the L2 way to cut the link). While the link is down the session ends and no attempt starts (the
    console's `mqtt:` lines: no `connecting` between `link_up = false` and the station address), then Nova connects
    again with no restart and the charge goes on."""
    unit = chain
    with _connected(unit) as (broker, _):
        banners, start = _restarts(unit), len(emu_log(unit))
        status, doc = api(unit, "POST", JOIN, {"wifi_ssid": EMU_SSID, "wifi_psk": EMU_PSK}, session=True)
        assert status == 202, (status, doc)
        wait_until(lambda: re.search(r"link_up = true", emu_log(unit)[start:]) and
                   "joined and stored" in emu_log(unit)[start:], timeout_s=90, what="the join to end", step_s=1)
        wait_state(unit, "connected", 120)
        log = emu_log(unit)[start:]
        down_ms = line_ms(log, r"link_up = false")
        up_ms = line_ms(log, r"link_up = true", down_ms - 1)
        states = states_in_log(log)
        _figures("station link cut", {"down_ms": down_ms, "up_ms": up_ms, "states": states})
        after = [s for ms, s in states if ms >= down_ms]
        # The session ended (`backoff`), the task waited for an address (`waiting_network`) and no attempt came before it.
        assert "waiting_network" in after and "connecting" in after, states
        assert after.index("waiting_network") < after.index("connecting"), \
            f"an attempt started before the station had an address: {states}"
        assert after[0] == "backoff", states
        assert _restarts(unit) == banners
        _wait_online(broker)
        assert _kind(unit) == "charging"


def test_scenario_topic_moved(chain):
    """Spec "Topic moved": the L1 reading is 12000, the installer stores another L1 topic; the reading is empty in the
    PUT's own answer and in the next read, a message on the old topic is no longer received, and one on the new
    topic is."""
    unit = chain
    with _connected(unit) as (broker, sub):
        broker.publish(L1, "12")
        wait_reading(unit, "grid_current_l1", lambda r: r and r["value_milli"] == 12_000)
        mark = sub.mark()
        answer = put(unit, settings(broker, grid_current_l1_topic="nova/meter/grid_current_l1_b"))
        assert answer["readings"]["grid_current_l1"] is None, answer
        assert _reading(unit, "grid_current_l1") is None
        # The session restarts for the new topic: wait for the new `online`, not for a state that may still be the old one.
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=30)
        wait_state(unit, "connected", 30)
        broker.publish(L1, "13")
        time.sleep(3)
        assert _reading(unit, "grid_current_l1") is None, "a message on the old topic was received"
        broker.publish("nova/meter/grid_current_l1_b", "7")
        wait_reading(unit, "grid_current_l1", lambda r: r and r["value_milli"] == 7_000)


def test_scenario_broker_set_to_mqtt_3_1_1(chain):
    """Spec "Broker set to MQTT 3.1.1": protocol 3.1.1 stored, the broker accepts it (its log: `(p4, c1, k30)`), the session has
    the same will (the chip held in reset: `offline` within 60 s), a retained value that the broker replays at the
    subscription is dropped and counted (the reading stays empty), and a live value that follows is kept."""
    unit = chain
    dropped = status_of(unit)["dropped"]["retained"]  # the counts run since the boot, not since the settings
    with _connected(unit, protocol="3.1.1", pre=lambda b: b.publish(POWER, "5000", retain=True)) as (broker, sub):
        ours = [line for _, line in broker.connections() if " as nova-l2 " in line]
        assert ours and "(p4, c1, k30)" in ours[-1], ours
        st = _dropped_retained(unit, dropped + 1)
        assert readings_of(unit)["grid_power"] is None, st
        broker.publish(POWER, "4200")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 4_200_000)
        banners = _restarts(unit)
        try:
            seconds = hold_in_reset_until_will(unit, sub)
            _figures("will after a chip reset (MQTT 3.1.1)", {"seconds": round(seconds, 1)})
            assert seconds <= WILL_BOUND_S
        finally:  # a failed check must not leave the chip in reset
            release_reset(unit)
        _after_boot(unit, banners)
        wait_state(unit, "connected", 120)
        assert get(unit)["protocol"] == "3.1.1"
    wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the chip reset")


class _Silent:
    """A TCP listener on the host that accepts one connection and never answers: the unit's attempt waits there for
    its CONNACK (the 10 s step bound). Records each byte with its host time."""

    def __init__(self):
        import socket as _socket
        self.listener = _socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen(1)
        self.port = self.listener.getsockname()[1]
        self.received: list[tuple[float, bytes]] = []
        self.closed_at: float | None = None
        self.accepted = threading.Event()
        self.thread = threading.Thread(target=self._serve, daemon=True)
        self.thread.start()

    def _serve(self) -> None:
        try:
            conn, _ = self.listener.accept()
        except OSError:
            return
        self.accepted.set()
        with conn:
            conn.settimeout(120)
            try:
                while chunk := conn.recv(4096):
                    self.received.append((time.monotonic(), chunk))
            except OSError:
                pass
            self.closed_at = time.monotonic()

    def __enter__(self) -> "_Silent":
        return self

    def __exit__(self, *exc) -> None:
        self.listener.close()
        self.thread.join(timeout=5)


_MQTT_STORED = re.compile(r"^\s*(\d+) +INFO +\S+: config: store Mqtt ok=true:", re.M)


def test_scenario_settings_change_cuts_a_pending_connect(chain):
    """Final safety review N1 (design D3): a settings change that arrives while an attempt waits for its CONNACK cuts the
    attempt at once instead of after the 1000 ms grace of a connected session (there is no DISCONNECT to send). The
    unit is pointed at a listener that accepts and never answers; once its CONNECT is out, the settings of the broker
    `home` are stored: from the store's `ok` line to the cut (`mqtt: backoff`, after the abort's flush of at most
    200 ms) at most 500 ms of device time (1000 ms and more before the fix), nothing more reaches the listener after
    the PUT (no `online`, no SUBSCRIBE), and the unit connects to `home`."""
    unit, home = chain, chain["broker"]
    with _Silent() as silent:
        put(unit, settings(home, port=silent.port))
        assert silent.accepted.wait(60), "no connection to the silent listener"
        wait_until(lambda: silent.received, timeout_s=15, what="the CONNECT", step_s=0.2)
        time.sleep(1)
        assert status_of(unit)["state"] == "connecting"
        start = len(emu_log(unit))
        put(unit, settings(home))
        put_at = time.monotonic()
        wait_state(unit, "connected", 60)
        wait_until(lambda: silent.closed_at, timeout_s=10, what="the silent connection to close", step_s=0.2)
    text = emu_log(unit)[start:]
    stored = _MQTT_STORED.search(text)
    assert stored, "no `config: store Mqtt ok=true` line"
    stored_ms = int(stored.group(1))
    cut = next((ms for ms, st in states_in_log(text) if st == "backoff" and ms >= stored_ms), None)
    late = [round(t - put_at, 2) for t, _ in silent.received if t > put_at]
    _figures("settings change during CONNECT", {"cut_after_store_ms": cut and cut - stored_ms, "late_bytes_s": late,
                                                "closed_after_put_s": round(silent.closed_at - put_at, 2)})
    assert cut is not None and cut - stored_ms <= 500, f"the pending attempt was cut {cut and cut - stored_ms} ms after the store"
    assert not late, f"bytes reached the old broker after the change: {late}"


# ---- 6.4 ---------------------------------------------------------------------------------------------------------

def _publish_and_read(unit, broker, topic: str, payload, key: str, check):
    broker.publish(topic, payload)
    return wait_reading(unit, key, lambda r: r is not None and check(r), what=f"{key} after {payload!r}")


def test_scenario_readings(chain):
    """Spec "Measurement payloads are raw numbers", "Other payloads give an error code", "Each quantity keeps only its latest
    reading", "Retained replays never reach the readings", read back through `GET installer/measurements`: an integer, a
    negative value with decimals (`-1234.5678` is -1234567, truncated), a decimal below the resolution, `unavailable`,
    JSON, an error replacing an earlier value, a payload over 32 bytes (`too_long`), one beyond the 32-bit range
    (`out_of_range`); a retained value on the topic at the subscription is dropped and counted and the live one that
    follows is kept (the option "use retained values" is off, named: spec "Retained value at subscription"). Every reading
    carries an age and `retained` false."""
    unit = chain
    dropped = status_of(unit)["dropped"]["retained"]  # the counts run since the boot, not since the settings
    with _connected(unit, use_retained=False, pre=lambda b: b.publish(L2, "7", retain=True)) as (broker, _):
        assert measurements(unit)["use_retained"] is False
        st = _dropped_retained(unit, dropped + 1)
        assert readings_of(unit)["grid_current_l2"] is None, st
        r = _publish_and_read(unit, broker, L2, "4200", "grid_current_l2", lambda r: r["value_milli"] == 4_200_000)
        assert r["retained"] is False, r
        r = _publish_and_read(unit, broker, L1, "12", "grid_current_l1", lambda r: r["value_milli"] == 12_000)
        assert 0 <= r["age_ms"] < 15_000 and "error" not in r and r["retained"] is False, r
        _publish_and_read(unit, broker, POWER, " -1234.5678 ", "grid_power", lambda r: r.get("value_milli") == -1_234_567)
        _publish_and_read(unit, broker, VOLT, "231.4", "grid_voltage", lambda r: r.get("value_milli") == 231_400)
        _publish_and_read(unit, broker, L3, "0.9996", "grid_current_l3", lambda r: r.get("value_milli") == 999)
        r = _publish_and_read(unit, broker, POWER, "unavailable", "grid_power", lambda r: r.get("error") == "not_a_number")
        assert "value_milli" not in r, r
        _publish_and_read(unit, broker, L1, '{"current":12}', "grid_current_l1", lambda r: r.get("error") == "not_a_number")
        _publish_and_read(unit, broker, L2, "12", "grid_current_l2", lambda r: r.get("value_milli") == 12_000)
        _publish_and_read(unit, broker, L2, "unknown", "grid_current_l2", lambda r: r.get("error") == "not_a_number")
        _publish_and_read(unit, broker, L3, "1" * 33, "grid_current_l3", lambda r: r.get("error") == "too_long")
        _publish_and_read(unit, broker, VOLT, "3000000", "grid_voltage", lambda r: r.get("error") == "out_of_range")
        st = status_of(unit)
        assert st["state"] == "connected" and st["dropped"]["retained"] == dropped + 1, st
        print(json.dumps(readings_of(unit)))


def test_scenario_measurements_without_an_installer_session(chain):
    """Spec "Measurements without an installer session": GET and PUT answer 401 without a session or with an unknown
    one, no topic is returned and nothing is stored."""
    unit = chain
    path = "/api/v1/installer/measurements"

    def stored():
        return {k: v for k, v in measurements(unit).items() if k not in ("readings", "mqtt_state")}

    before = stored()
    body = {**before, "grid_power_topic": "nova/meter/not_stored"}
    for auth in ({}, {"Authorization": "Bearer " + "0" * 64}):
        for method, sent in (("GET", b""), ("PUT", json.dumps(body).encode())):
            status, _, doc = http_request(unit["port"], method, path, body=sent,
                                          headers={"Content-Type": "application/json", **auth})
            assert (status, doc["error"]["code"]) == (401, "unauthorized"), (method, auth, status, doc)
            assert "nova/meter" not in json.dumps(doc), doc
    assert stored() == before


def test_scenario_six_values_arrive_under_their_names(chain):
    """m2-measurements-page INV2: six distinct values on six distinct topics, each read back under its own quantity."""
    unit = chain
    limit = "nova/meter/power_limit"
    sent = {"grid_power": (POWER, 1500), "grid_current_l1": (L1, 11), "grid_current_l2": (L2, 12),
            "grid_current_l3": (L3, 13), "grid_voltage": (VOLT, 231), "grid_power_limit": (limit, 4000)}
    with _connected(unit, grid_power_limit_topic=limit) as (broker, _):
        try:
            for topic, value in sent.values():
                broker.publish(topic, str(value))
            for key, (_, value) in sent.items():
                wait_reading(unit, key, lambda r: r is not None and r.get("value_milli") == value * 1000)
            got = readings_of(unit)
            assert {k: got[k] and got[k].get("value_milli") for k in sent} == {k: v * 1000 for k, (_, v) in sent.items()}, got
        finally:
            put(unit, settings(broker, grid_power_limit_topic=""))  # absent keeps it: cleared for the tests after


@pytest.mark.parametrize("protocol", ["5", "3.1.1"])
def test_scenario_retained_value_allowed(chain, protocol):
    """Spec "Retained value allowed" and "Live value clears the mark", under both protocols: with "use retained values" on and
    a retained `5000` on the grid power topic at the subscription, the reading is 5,000,000 marked `retained` and
    `dropped.retained` does not move (a topic that holds nothing stays empty); a live `4200` then replaces it and the mark
    goes."""
    unit = chain
    dropped = status_of(unit)["dropped"]["retained"]  # the counts run since the boot, not since the settings
    with _connected(unit, protocol=protocol, use_retained=True, pre=lambda b: b.publish(POWER, "5000", retain=True)) as (broker, _):
        if protocol == "3.1.1":
            ours = [line for _, line in broker.connections() if " as nova-l2 " in line]
            assert ours and "(p4, c1, k30)" in ours[-1], ours
        assert measurements(unit)["use_retained"] is True
        r = wait_reading(unit, "grid_power", lambda r: r is not None, what="the retained seed as a reading")
        assert r["value_milli"] == 5_000_000 and r["retained"] is True and "error" not in r, r
        assert r["age_ms"] >= 0, r
        st = status_of(unit)
        assert st["dropped"]["retained"] == dropped and readings_of(unit)["grid_current_l1"] is None, st
        broker.publish(POWER, "4200")
        r = wait_reading(unit, "grid_power", lambda r: r is not None and r["value_milli"] == 4_200_000)
        assert r["retained"] is False, r
        assert status_of(unit)["dropped"]["retained"] == dropped


def test_scenario_option_turned_on(chain):
    """Spec "Option turned on": the grid power reading is a live 4,200,000 (the broker also holds a retained `5000` that the
    option-off session dropped and counted); the installer stores the option on. From the PUT's 200 on, every read of the status
    shows the reading absent or marked retained with the replayed 5,000,000, never the old live value, until a new live
    publish replaces it and the mark goes."""
    unit = chain
    with _connected(unit, use_retained=False, pre=lambda b: b.publish(POWER, "5000", retain=True)) as (broker, _):
        broker.publish(POWER, "4200")
        r = wait_reading(unit, "grid_power", lambda r: r is not None and r["value_milli"] == 4_200_000)
        assert r["retained"] is False, r
        answer = put(unit, settings(broker, use_retained=True))
        seen = [answer["readings"]["grid_power"]]  # the PUT's own answer is the first read

        def check(r):
            assert r is None or (r["retained"] is True and r["value_milli"] == 5_000_000), f"read {len(seen)} after the PUT: {r}"
            return r

        assert answer["use_retained"] is True
        check(seen[0])

        def replayed():
            seen.append(readings_of(unit)["grid_power"])
            return check(seen[-1])

        wait_until(replayed, timeout_s=60, what="the retained replay as a reading", step_s=0.05)
        _figures("option turned on", {"reads_after_put": len(seen), "absent_reads": sum(r is None for r in seen)})
        broker.publish(POWER, "4300")
        r = wait_reading(unit, "grid_power", lambda r: r is not None and r["value_milli"] == 4_300_000)
        assert r["retained"] is False, r


def _oversized_under_3_1_1(unit):
    """A 2000-byte message on a measurement topic under MQTT 3.1.1: the session ends, Nova reconnects, the earlier reading
    stays. Returns the oversized count before and after, and the status right after the end."""
    with _connected(unit, protocol="3.1.1") as (broker, _):
        broker.publish(POWER, "1500")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_500_000)
        before = status_of(unit)["dropped"]["oversized"]
        broker.publish(POWER, b"9" * 2000)
        published = time.monotonic()
        # An error of this publish: its age is shorter than the time since the publish (an older one is another test's).
        ended = wait_until(lambda: (s := status_of(unit))["last_error"] == "protocol"
                           and s["last_error_age_ms"] < (time.monotonic() - published) * 1000 + 500 and s,
                           timeout_s=15, what="the session to end", step_s=0.2)
        began = time.monotonic()
        wait_state(unit, "connected", 90)
        st = status_of(unit)
        _figures("oversized 3.1.1", {"last_error": st["last_error"], "oversized_before": before,
                                      "oversized_after": st["dropped"]["oversized"],
                                      "reconnected_after_s": round(time.monotonic() - began, 1)})
        assert readings_of(unit)["grid_power"]["value_milli"] == 1_500_000, readings_of(unit)
        return before, st["dropped"]["oversized"], ended


def test_scenario_oversized_packet_under_mqtt_3_1_1(chain):
    """Spec "Oversized packet under MQTT 3.1.1", the session half: a 2000-byte message on a measurement topic ends the session
    (the broker is not told the 512-byte bound; the status shows the error `protocol`), Nova reconnects with the
    backoff and the earlier reading is still there."""
    _oversized_under_3_1_1(chain)


def test_scenario_oversized_packet_is_counted_under_mqtt_3_1_1(chain):
    """Spec "Oversized packet under MQTT 3.1.1", the count half: the oversized count increases by one. (minimq reports a
    packet over its buffer as a malformed one, so the count is of oversized or malformed packets, design A19.)"""
    before, after, ended = _oversized_under_3_1_1(chain)
    assert after == before + 1, f"oversized {before} -> {after} after the session ended with {ended['last_error']}"


def test_scenario_oversized_message_under_mqtt_5(chain):
    """Spec "Oversized message under MQTT 5" (design A23): Nova announces 512 bytes as its maximum packet size; a 2000-byte
    message on a measurement topic is withheld by Mosquitto, the session stays connected (no `mqtt:` state line in
    the console after the publish), the reading is unchanged and the oversized count does not move. If Mosquitto sends the
    packet anyway the session ends, which this test reports as a failure naming A23."""
    unit = chain
    with _connected(unit) as (broker, _):
        broker.publish(POWER, "1500")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_500_000)
        start, oversized = len(emu_log(unit)), status_of(unit)["dropped"]["oversized"]  # the count runs since the boot
        broker.publish(POWER, b"9" * 2000)
        time.sleep(10)
        st = status_of(unit)
        changed = states_in_log(emu_log(unit)[start:])
        assert st["state"] == "connected" and not changed and st["dropped"]["oversized"] == oversized, \
            f"A23: Mosquitto sent the oversized packet (or the session ended otherwise): {st} {changed}"
        assert readings_of(unit)["grid_power"]["value_milli"] == 1_500_000, readings_of(unit)
        broker.publish(POWER, "1600")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_600_000)


def test_scenario_restart_empties_the_readings(chain):
    """Spec "Restart": after an installer restart every reading is empty until a message arrives (nothing is stored)."""
    unit = chain
    with _connected(unit) as (broker, _):
        broker.publish(POWER, "1500")
        broker.publish(L1, "12")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_500_000)
        wait_reading(unit, "grid_current_l1", lambda r: r and r["value_milli"] == 12_000)
        banners = _restarts(unit)
        status, doc = api(unit, "POST", RESTART, {}, session=True)
        assert (status, doc) == (202, {}), (status, doc)
        _after_boot(unit, banners)
        first = wait_until(lambda: measurements(unit), timeout_s=60, what="the measurements after the restart", step_s=1)
        assert all(first["readings"][k] is None for k in QUANTITIES), first["readings"]
        wait_state(unit, "connected", 90)
        assert all(readings_of(unit)[k] is None for k in QUANTITIES)
        broker.publish(POWER, "1700")
        wait_reading(unit, "grid_power", lambda r: r and r["value_milli"] == 1_700_000)


# ---- 6.6 ---------------------------------------------------------------------------------------------------------

# `config: store <Key> begins` of the console; the charging chain saves its energy meter every 300 s, whatever MQTT does.
_STORES = re.compile(r"config: store (\w+) begins")


def _nvs_erases(unit) -> int:
    status, _, doc = http_request(unit["port"], "GET", "/api/v1/info", timeout=20)
    assert status == 200 and "flash_erases" in doc, (status, doc)
    return doc["flash_erases"]["nvs"]


def _traffic(unit, seconds: int, restarts: int) -> dict:
    """One message per second on each of the five topics for `seconds`, with `restarts` broker restarts spread over it;
    returns what the flash did: the `config: store` lines and the `nvs` erase count, both from after the setup."""
    with _connected(unit) as (broker, _):
        time.sleep(10)  # the PUT's own store has ended
        stores, erases = len(_STORES.findall(emu_log(unit))), _nvs_erases(unit)
        feeder = Feeder(broker, list(TOPICS.values()))
        t0, restarted, next_restart, sent = time.monotonic(), 0, seconds / (restarts + 1), 0
        try:
            while time.monotonic() - t0 < seconds:
                tick = time.monotonic()
                if restarted < restarts and tick - t0 >= next_restart * (restarted + 1):
                    sent += feeder.sent
                    feeder.close()
                    broker.stop()
                    time.sleep(3)
                    broker.resume()
                    wait_state(unit, "connected", 90)
                    feeder = Feeder(broker, list(TOPICS.values()))
                    restarted += 1
                    continue
                assert feeder.alive(), "a publisher ended"
                feeder.tick()
                time.sleep(max(0.0, 1.0 - (time.monotonic() - tick)))
        finally:
            feeder.close()
        st, readings = status_of(unit), readings_of(unit)
        figures = {"seconds": seconds, "restarts": restarted, "messages_per_topic": sent + feeder.sent,
                   "stores_after": [k for k in _STORES.findall(emu_log(unit))[stores:] if k != "Energy"],
                   "energy_stores_after": _STORES.findall(emu_log(unit))[stores:].count("Energy"),
                   "nvs_erases_after": _nvs_erases(unit) - erases, "state": st["state"],
                   "ages_ms": {k: (readings[k] or {}).get("age_ms") for k in QUANTITIES}}
        _figures(f"traffic {seconds} s", figures)
        return figures


def _assert_no_writes(figures: dict) -> None:
    assert figures["state"] == "connected", figures
    assert figures["stores_after"] == [], f"`config: store` lines (but the energy meter's) after the setup: {figures}"
    assert figures["nvs_erases_after"] == 0, f"nvs erased after the setup: {figures}"
    assert all(a is not None and a < 15_000 for a in figures["ages_ms"].values()), f"readings stale: {figures}"


@pytest.mark.skipif(os.environ.get("NOVA_L2_SOAK") != "1", reason="NOVA_L2_SOAK not set (manual soak, about 11 minutes)")
def test_scenario_ten_minutes_of_readings(chain):
    """Invariant I7, spec "Ten minutes of readings" (task 6.6): 10 minutes at one message per second on each of the five topics and 5
    broker restarts. A manual local soak (owner decision 2026-12-11: never in CI or nightly); `NOVA_L2_MQTT_SOAK_S`
    shortens it with `NOVA_L2_TRIAL=1` for a trial of the code path (a shortened run without the flag fails)."""
    seconds = int(os.environ.get("NOVA_L2_MQTT_SOAK_S", "600"))
    assert seconds == 600 or os.environ.get("NOVA_L2_TRIAL") == "1", "a shortened soak needs NOVA_L2_TRIAL=1"
    _assert_no_writes(_traffic(chain, seconds, 5))


# ---- final safety review S1 ---------------------------------------------------------------------------------------

def test_scenario_main_stack_after_connect_and_settings_put(chain):
    """Final safety review S1: after a connect to a fresh broker and a settings PUT that moves a topic (the session
    future built by `try_box_with`, the settings copy, minimq's decoder, `parse_mqtt` and the staging all ran on this
    boot, with the tests before in the module), the main stack's high-water mark (`STACK main high-water`, the source of
    test_image_validity.py) is at most 24,576 B."""
    unit = chain
    with _connected(unit) as (broker, sub):
        mark = sub.mark()
        put(unit, settings(broker, grid_current_l1_topic="nova/meter/grid_current_l1_b"))
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=30)
        wait_state(unit, "connected", 30)
        broker.publish("nova/meter/grid_current_l1_b", "7")
        wait_reading(unit, "grid_current_l1", lambda r: r and r["value_milli"] == 7_000)
        top = main_stack_high_water(unit["emu_log"], after_ms=stats(unit)["uptime_ms"])
    _figures("main stack high-water", {"bytes": top})
    assert top <= STACK_BOUND, f"main stack high-water {top} B"


# ---- m2-grid-voltage 3.2 and 3.2b -----------------------------------------------------------------------------------

def _voltage(unit) -> tuple[int, str, dict]:
    """The state's effective voltage: value in mV, source, and the measurement document."""
    m = try_state(unit)["measurements"]
    return m["voltage_mv"]["value"], m["voltage_source"], m["voltage_mv"]


def _wait_voltage(unit, value: int, source: str, timeout_s: float = 30) -> dict:
    last: list = [None]

    def ready():
        v = _voltage(unit)
        last[0] = v[:2]
        return v[2] if v[:2] == (value, source) else None

    try:
        return wait_until(ready, timeout_s=timeout_s, what=f"voltage {value} {source}", step_s=0.5)
    except AssertionError as e:
        raise AssertionError(f"{e}; last seen {last[0]}") from None


def _stays_voltage(unit, value: int, source: str, seconds: float = 6) -> None:
    """The effective voltage is `value` and `source` at every read for `seconds` (a control turn is about 1 s)."""
    end = time.monotonic() + seconds
    while True:
        assert _voltage(unit)[:2] == (value, source), f"the effective voltage moved: {_voltage(unit)[:2]}"
        if time.monotonic() > end:
            return
        time.sleep(0.5)


def test_scenario_measured_voltage_follows_the_mqtt_reading(chain):
    """m2-grid-voltage task 3.2 (spec `grid-measurement`, `local-api` "Measured voltage" and "Nominal voltage"): a live 236.4 on
    the voltage topic makes `measurements.voltage_mv.value` 236400 with `voltage_source` `measured` (no age limit: `stale`
    false); `unavailable` and then 500 (500000 mV, above the range) leave it unchanged; storing new MQTT settings gives
    back the nominal voltage; a new live 236.4 and then disabling MQTT gives the nominal voltage again (A23); with "use
    retained values" on, a retained 241 at the subscription changes nothing (the status shows it as a retained reading)."""
    unit = chain
    with _connected(unit, use_retained=False) as (broker, sub):
        nominal, source, doc = _voltage(unit)
        assert source == "nominal" and doc["age_ms"] == 0 and doc["stale"] is False, (nominal, source, doc)
        assert nominal != 236_400
        # "Live reading".
        broker.publish(VOLT, "236.4")
        doc = _wait_voltage(unit, 236_400, "measured")
        assert doc["stale"] is False and 0 <= doc["age_ms"] < 15_000, doc
        # "Payload error after a usable reading" and "Out-of-range value": seen by the client, not used.
        broker.publish(VOLT, "unavailable")
        wait_reading(unit, "grid_voltage", lambda r: r is not None and r.get("error") == "not_a_number")
        _stays_voltage(unit, 236_400, "measured")
        broker.publish(VOLT, "500")
        wait_reading(unit, "grid_voltage", lambda r: r is not None and r.get("value_milli") == 500_000)
        _stays_voltage(unit, 236_400, "measured")
        # "MQTT settings changed": any store of the MQTT settings (a topic moved here) gives back the nominal voltage.
        mark = sub.mark()
        put(unit, settings(broker, use_retained=False, grid_current_l1_topic="nova/meter/grid_current_l1_c"))
        sub.wait(AVAILABILITY, "online", mark=mark, timeout_s=60)  # not the old session's `connected`
        wait_state(unit, "connected", 20)
        _wait_voltage(unit, nominal, "nominal")
        # "MQTT disabled".
        broker.publish(VOLT, "236.4")
        _wait_voltage(unit, 236_400, "measured")
        put(unit, settings(broker, enabled=False))
        _wait_voltage(unit, nominal, "nominal")
        _stays_voltage(unit, nominal, "nominal")
    # "Retained replay ignored": option on, a retained 241 at the subscription, no live reading yet.
    with _connected(unit, use_retained=True, pre=lambda b: b.publish(VOLT, "241", retain=True)) as (broker, _):
        r = wait_reading(unit, "grid_voltage", lambda r: r is not None)
        assert r["value_milli"] == 241_000 and r["retained"] is True, r
        _stays_voltage(unit, nominal, "nominal")
        _figures("grid voltage", {"nominal_mv": nominal, "measured_mv": 236_400})
    _on_home(unit)


_RAPI_LINE = re.compile(r"^\s*(\d+) INFO +rapi: \d+ (TX|RX) (\$\S.*)$", re.M)
_REBOOT_EVENT = re.compile(r"charger: event \d+ ControllerRebooted \{ lost_notice: (true|false) \}")


def _relay_voltage(unit) -> str:
    """The `voltage_mv=` of the relay's `state` (the relay's model of the controller, A15): a number or `-` once forgotten."""
    reply = _control(unit["relay_ctl"], "state")
    assert reply.startswith("ok "), reply
    return dict(kv.split("=", 1) for kv in reply[3:].split())["voltage_mv"]


def _gg_voltages(console: str) -> list[tuple[int, int]]:
    """(device ms, mV) of every `$GG` reply in `console`: the `$OK <ma> <mv>` that follows a `$GG` frame."""
    out, asked = [], False
    for m in _RAPI_LINE.finditer(console):
        ms, direction, text = int(m.group(1)), m.group(2), m.group(3)
        if direction == "TX":
            asked = text.startswith("$GG")
        elif asked and text.startswith("$OK"):
            asked = False
            out.append((ms, int(text.split()[2].split("^")[0].split("*")[0])))
    return out


def _sv_frames(console: str) -> list[tuple[int, int]]:
    return [(int(m.group(1)), int(m.group(2))) for m in re.finditer(r"^\s*(\d+) INFO +rapi: \d+ TX \$SV (\d+)", console, re.M)]


def test_scenario_controller_follows_the_voltage_and_a_lost_reboot_is_seen(chain):
    """m2-grid-voltage task 3.2b (spec `rapi-link` "The controller voltage follows the effective voltage" and "Reboot after
    a voltage change"). The relay (`--augment`) answers `$SV` itself and rewrites the `$GG` voltage to it. With the boot
    lock disabled (`reboot nolock`), so that the voltage check is the only detector: a measured 236.4 V makes Nova send
    `$SV 236400`, and the relay's `$GG` reads 236400 mV; then `reboot nolock no-ab` (the relay forgets the voltage, sends
    no `$AB`) is noticed by the next `$GG` (the simulator's own voltage, not the reference): the event
    `ControllerRebooted { lost_notice: true }` is logged and the resync sends `$SV 236400` again. The relay is restored
    with `reboot lock` at the end. The real controller's `$GG` is L3 (task 5.1)."""
    unit = chain
    relay = unit["relay_ctl"]
    _on_home(unit)
    broker = unit["broker"]
    try:
        assert _control(relay, "reboot nolock") == "ok"
        wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the reboot")
        wait_until(lambda: _relay_voltage(unit) != "-", timeout_s=60, what="the resync `$SV` after the reboot", step_s=1)
        start = len(emu_log(unit))
        broker.publish(VOLT, "236.4")
        _wait_voltage(unit, 236_400, "measured")
        # The 30 s spacing after the resync `$SV` and the `$GG` window delay the frame: wait for it, then for the reply.
        wait_until(lambda: (236_400 in [mv for _, mv in _sv_frames(emu_log(unit)[start:])]) or None, timeout_s=120,
                   what="`$SV 236400` on the console", step_s=1)
        sv_ms = next(ms for ms, mv in _sv_frames(emu_log(unit)[start:]) if mv == 236_400)
        wait_until(lambda: any(ms > sv_ms and mv == 236_400 for ms, mv in _gg_voltages(emu_log(unit)[start:])),
                   timeout_s=60, what="a `$GG` reply of 236400 mV after the `$SV`", step_s=1)
        assert _relay_voltage(unit) == "236400", _relay_voltage(unit)
        before = [mv for ms, mv in _gg_voltages(emu_log(unit)[start:]) if ms > sv_ms]
        assert set(before) == {236_400}, f"`$GG` voltages after the `$SV`: {before}"
        # The reboot without `$AB` and with the lock still off: only the voltage check can see it.
        start = len(emu_log(unit))
        assert _control(relay, "reboot nolock no-ab") == "ok"
        assert _relay_voltage(unit) == "-"
        text = wait_until(lambda: _REBOOT_EVENT.search(emu_log(unit)[start:]) and emu_log(unit)[start:], timeout_s=60,
                          what="the lost reboot event", step_s=0.5)
        events = _REBOOT_EVENT.findall(text)
        assert events == ["true"], f"reboot events after the relay's `reboot nolock no-ab`: {events}"
        assert "RX $AB" not in text.split("ControllerRebooted")[0], "an `$AB` reached Nova"
        wait_until(lambda: any(mv == 236_400 for _, mv in _sv_frames(emu_log(unit)[start:])) or None, timeout_s=60,
                   what="`$SV 236400` in the resync", step_s=0.5)
        text = emu_log(unit)[start:]
        gg = _gg_voltages(text)
        first_sv = min(ms for ms, mv in _sv_frames(text) if mv == 236_400)
        assert gg and gg[0][1] != 236_400, f"the `$GG` after the reboot read the reference: {gg}"
        wait_until(lambda: _relay_voltage(unit) == "236400", timeout_s=30, what="the relay holding 236400 again", step_s=1)
        wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the lost reboot")
        _figures("lost reboot voltage", {"gg_after_reboot_mv": [mv for ms, mv in gg if ms < first_sv],
                                         "sv_frames": [mv for _, mv in _sv_frames(text)]})
    finally:
        assert _control(relay, "reboot lock") == "ok"
        wait_kind(unit, "charging", CHARGE_WAIT_S, "the charge after the relay is restored")
