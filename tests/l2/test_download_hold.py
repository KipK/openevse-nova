"""L2: the charge during a download (change `m6-github-update`, task 4.1; spec `published-updates`, "A download has the
guards of an upload" and its failure modes). The hold itself is that of an upload (test_ota_hold.py): here is what a
download changes, MQTT and its readings gone for the whole of it, and what users do meanwhile.

One charging unit on the chain of `test_reset.chain_unit`, with load shedding and its readings over MQTT, a time server
for the schedule, and the two badges of the fixture. The site fails at the end of every download but the last, which
installs the version. Until then the charge comes back by itself, so each test starts from a charge.

The simulator shows no vehicle plugged in while its controller sleeps (design A20 of `m2-ota-not-while-charging`): the
state of the controller is read, 254 is asleep.

L2 evidence only. Needs NOVA_L2_HTTP=1, NOVA_L2_MQTT=1, NOVA_L2_SNTP=1, NOVA_L2_CONTROL=1 and NOVA_L2_AUGMENT=1, esp32s3
only. Logs in `artifacts/download-hold/`.
"""
import http.client
import json
import os
import threading
import time

import pytest

from console_support import api
from download_support import (JSON, OPENS, ROUTE, RUNS, SNTP_PORT, after_mqtt, download, failed, images_of_the_site,
                              ready_site, received, start, times, update_over, wait_received)
from mqtt_support import Broker, nvs_args, wait_state
from nvs_support import SECTOR
from ota_chain import (ARTIFACTS, GATES_EVENT, HOLD_PROVEN, UPDATE_GATE_BIT, ChainEmu, banners, build_suffix,
                       control_frames, forbidden_frames, hold_in_state, login_token, post_json, relay_text, sim_post,
                       sim_state, state_doc, uptime_ms, wait_charging, wait_confirmed, wait_lock_released, wait_log,
                       wait_status)
from rfid_support import ACCESS, BADGE_A, installer, present
from shedding_support import Plant, Pub, cap_of, put_shedding, wait_for
from sntp_server import SntpServer
from test_http import STATION, wait_until
from test_ota import BANNER, _auth, _log, curl_upload
from test_ota_hold import ASLEEP, DWELL_MS, STAMP_LAG_MS, _check_release, _first_fe_after, _released
from test_reset import chain_unit
from test_schedule import MODE, NO_SCHEDULE, SCHEDULE, _minutes_ahead, _put, _slot
from tls_support import GATEWAY
from ws_client import WsClient

pytestmark = [*RUNS, *(pytest.mark.skipif(os.environ.get(name) != "1", reason=f"{name} not set")
                       for name in ("NOVA_L2_CONTROL", "NOVA_L2_AUGMENT"))]
WORKDIR = ARTIFACTS / "download-hold"
MQTT_BACK_MS = 2000  # the spec: a connection attempt after a failed download


@pytest.fixture(scope="module")
def images():
    return images_of_the_site()


@pytest.fixture(scope="module")
def unit(images):
    WORKDIR.mkdir(parents=True, exist_ok=True)
    with Broker() as broker, SntpServer(SNTP_PORT, ["good"]):
        mqtt, secrets = nvs_args(broker)
        with chain_unit(images["a_merged"], WORKDIR / "unit", emu_timeout="3600s", secrets=secrets or None,
                        nvs_args=("--sntp-server", GATEWAY, "--rfid", "free", *mqtt)) as raw:
            emu, pub = ChainEmu(raw), Pub(broker)
            plant = Plant(raw, pub)
            plant.house_w = 1000
            try:
                wait_confirmed(emu)
                wait_lock_released(emu)
                raw["plant"] = plant
                yield emu
            finally:
                plant.close()
                pub.close()


@pytest.fixture
def site(unit, images):
    wait_charging(unit)
    with ready_site(unit, images, WORKDIR) as site:
        site.range_s = 0.1
        yield site


def _parked(unit) -> None:
    """The vehicle has enough, and stays plugged in."""
    sim_post(unit, "/api/ev/stop_charge")
    wait_status(unit, ("connected",), "the vehicle connected, not charging")


def _held(unit, site) -> tuple[threading.Thread, dict, int]:
    """A download under a proven hold, past its first ranges. The last item is where its console starts."""
    wait_state(unit.unit, "connected", 90)
    mark = len(_log(unit))
    thread, result = start(unit, "v1.2.0")
    hold_in_state(unit)
    wait_received(unit, 5 * SECTOR)
    assert wait_log(unit, HOLD_PROVEN, mark).group(3) == "proven, held"
    assert sim_state(unit) == ASLEEP
    assert after_mqtt(_log(unit)[mark:], OPENS) >= 0, "a connection before the end of MQTT's session"
    return thread, result, mark


def _fails(unit, site, thread, result, mark: int) -> None:
    """The site answers 503: the download ends, MQTT comes back at once, and the image of before still runs."""
    assert sim_state(unit) == ASLEEP
    assert not [f for f in control_frames(_log(unit)[mark:]) if f[1] != "FS"], "a frame during the hold"
    site.fails_from = 0
    thread.join(timeout=30)
    failed(result, 502, "download_failed", "http")
    update_over(unit)
    wait_state(unit.unit, "connected", 30)
    text = _log(unit)[mark:]
    back = times(text, "mqtt: connecting$")[0] - times(text, r"ota: upload refused \(502")[0]
    assert 0 <= back <= MQTT_BACK_MS, back
    assert BANNER not in text and build_suffix(unit) == "a"


def test_scenario_charge_in_progress(unit, site):
    """A vehicle charges: 409 `charge_in_progress`, no connection to the site, and the charge goes on."""
    mark = len(_log(unit))
    status, doc = download(unit, "v1.2.0")
    failed({"status": status, "doc": doc}, 409, "charge_in_progress")
    time.sleep(3)
    assert not site.connections and not control_frames(_log(unit)[mark:])
    assert state_doc(unit)["status"]["kind"] == "charging" and sim_state(unit) == 3


def test_scenario_user_pause_kept_after_a_failed_download(unit, site):
    """The user has paused the charge. A download that fails leaves that pause: no `$FE` for longer than the dwell, and
    the user's resume starts the charge again."""
    assert post_json(unit, "/api/v1/commands/pause", {})[0] == 200
    wait_status(unit, ("paused",), "the user's pause")
    thread, result, mark = _held(unit, site)
    _fails(unit, site, thread, result, mark)
    ended = _released(unit, mark)
    wait_until(lambda: uptime_ms(unit) >= ended + DWELL_MS + 5000, timeout_s=90, what="longer than the dwell")
    assert not [f for f in control_frames(_log(unit)[mark:]) if f[1] != "FS"]
    status = state_doc(unit)["status"]
    assert (status["kind"], status["paused_by"]) == ("paused", "user_pause"), status
    assert post_json(unit, "/api/v1/commands/resume", {})[0] == 200
    wait_charging(unit)


@pytest.mark.parametrize("fallback", ["min", "stop"])
def test_scenario_load_shedding_without_its_readings(unit, site, fallback):
    """Load shedding is on, and its readings come over MQTT, which is away during the download: the fallback applies to
    a charge already paused. The download fails. With `stop`, the charge starts again the dwell after the readings are
    back, and with `min` the dwell after the end of the hold."""
    raw, plant = unit.unit, unit.unit["plant"]
    plant.running = True
    put_shedding(raw, {"enabled": True, "power_limit_w": 9000, "current_limit_ma": None, "refresh_delay_s": 10,
                       "fallback": fallback, "rise_filter_s": 0})
    wait_for(raw, lambda s: s["shedding"]["state"] == "active", "load shedding on its readings")
    _parked(unit)
    thread, result, mark = _held(unit, site)
    sim_post(unit, "/api/ev/request_charge")
    _, seen = wait_for(raw, lambda s: s["shedding"]["state"] == "fallback", "the fallback", 30)
    assert cap_of(seen) == {"stop": 0, "min": 6000}[fallback], seen["limits"]
    assert received(unit) > 0
    _fails(unit, site, thread, result, mark)
    wait_for(raw, lambda s: s["shedding"]["state"] == "active", "the readings back", 30)
    live = uptime_ms(unit)
    _, fe = _check_release(unit, mark, f"load shedding, {fallback}")
    print(f"{fallback}: readings back at {live} ms, `$FE` at {fe} ms")
    if fallback == "stop":
        assert fe >= live + DWELL_MS - 2000  # of the two requests that gave `live`
    wait_charging(unit)
    if fallback == "min":
        return  # the readings go on: `stop` pauses nothing when it is set
    plant.running = False
    put_shedding(raw, {"enabled": False, "power_limit_w": None, "current_limit_ma": None, "refresh_delay_s": 10,
                       "fallback": "min", "rise_filter_s": 0})


def test_scenario_slot_and_resume_during_a_download(unit, site):
    """A slot of the schedule starts during the download, and the user asks to resume: the charge stays paused. The
    download fails, and the charge starts the dwell after the end of the hold."""
    slot = _minutes_ahead(0)
    if slot - time.time() < 20:
        slot += 60
    _put(unit.unit, [_slot(slot, 5)])
    assert post_json(unit, MODE, {"mode": "scheduled"})[0] == 200
    wait_until(lambda: (now := state_doc(unit))["closed_gates"] == ["schedule"] and now["status"]["kind"] == "paused",
               timeout_s=30, what="the schedule waiting")
    site.range_s = 0.25
    thread, result, mark = _held(unit, site)
    assert state_doc(unit)["schedule"]["in_slot"] is False
    status, _, doc = post_json(unit, "/api/v1/commands/resume", {})
    assert (status, doc["error"]["code"]) == (409, "gate_closed") and "firmware_update" in doc["error"]["gates"], doc
    wait_until(lambda: state_doc(unit)["schedule"]["in_slot"], timeout_s=100, what="the slot")
    time.sleep(3)
    _fails(unit, site, thread, result, mark)
    ended = _released(unit, mark)
    assert _first_fe_after(unit, mark, ended) >= ended + DWELL_MS - STAMP_LAG_MS
    wait_charging(unit)
    assert post_json(unit, MODE, {"mode": "normal"})[0] == 200
    assert api(unit.unit, "PUT", SCHEDULE, NO_SCHEDULE)[0] == 200


def test_scenario_badge_during_a_download(unit, site):
    """Charging needs a badge. A known one presented during the download changes nothing, like a resume: the charge
    stays paused, also after the download has failed. Presented again, it starts the charge."""
    _parked(unit)
    status, doc = installer(unit.unit, "PUT", ACCESS, {"required": True, "remote_start": False})
    assert status == 200, (status, doc)
    wait_until(lambda: "rfid" in state_doc(unit)["closed_gates"], timeout_s=30, what="a badge needed")
    sim_post(unit, "/api/ev/request_charge")
    thread, result, mark = _held(unit, site)
    present(unit.unit, BADGE_A)
    _fails(unit, site, thread, result, mark)
    assert state_doc(unit)["rfid"] == "waiting" and sim_state(unit) == ASLEEP
    present(unit.unit, BADGE_A)
    wait_charging(unit)
    assert not [b for ms, b in control_frames(_log(unit)[mark:]) if b == "FE" and ms < _released(unit, mark)]
    status, doc = installer(unit.unit, "PUT", ACCESS, {"required": False, "remote_start": False})
    assert status == 200, (status, doc)


def test_scenario_vehicle_plugged_in_during_a_download_without_its_client(unit, site, images):
    """Two event streams are open, so the download passes its admission on the smaller reserve of a proven hold. The
    client that asked for it goes away at 30 %. A vehicle is plugged in and asks for a charge: the controller sleeps to
    the end. An upload is answered 409 `update_in_progress`. The download completes, the new image starts, and the
    vehicle charges."""
    sim_post(unit, "/api/ev/disconnect")
    wait_status(unit, ("disconnected",), "no vehicle")
    wait_state(unit.unit, "connected", 90)
    small = WORKDIR / "second.bin"
    small.write_bytes(images["site"]["v1.2.0"][:SECTOR])
    boot, mark, relay, auth = banners(unit), len(_log(unit)), len(relay_text(unit)), _auth(unit)
    streams = [WsClient.connect(unit.port, host=STATION) for _ in range(2)]
    client = http.client.HTTPConnection("127.0.0.1", unit.port, timeout=30)
    states: set[int] = set()
    try:
        client.request("POST", ROUTE, json.dumps({"version": "v1.2.0"}), {**JSON, **auth, "Host": STATION})
        wait_received(unit, 120 * SECTOR)
        client.sock.close()
        assert wait_log(unit, HOLD_PROVEN, mark).group(3) == "proven, held"
        sim_post(unit, "/api/ev/connect")
        sim_post(unit, "/api/ev/request_charge")
        second = curl_upload(unit, small, WORKDIR, token=login_token(unit))
        assert (second["status"], second["code"]) == (409, "update_in_progress"), second

        def switched() -> bool:
            states.add(sim_state(unit))
            return "switched, otadata read back" in _log(unit)[mark:]

        wait_until(switched, timeout_s=180, what="the switch", step_s=0.5)
        states.add(sim_state(unit))
    finally:
        for stream in streams:
            stream.close()
    assert states == {ASLEEP}, states
    assert len(site.connections) == 1
    wait_until(lambda: banners(unit) > boot, timeout_s=90, what="the restart")
    old = _log(unit)[mark:]
    held = next(int(m[1]) for m in GATES_EVENT.finditer(old) if int(m[2]) & UPDATE_GATE_BIT)
    at_the_switch = times(old, r"ota: upload \d+: switched")[0] - held
    at_the_restart = times(old, "restart: configuration settled")[0] - held
    print(f"age of the hold: {at_the_switch} ms at the switch, {at_the_restart} ms at the restart")
    wait_until(lambda: build_suffix(unit) == "b", timeout_s=120, what="image b on the API")
    wait_charging(unit)
    assert not forbidden_frames(relay_text(unit, relay)) and not forbidden_frames(_log(unit)[mark:])
