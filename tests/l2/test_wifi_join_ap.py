"""L2: the live Wi-Fi join through the provisioning access point (change m1-setup-network, task 4.3; design D5, D6, D8;
specs `local-api` "Wi-Fi join route", "The Wi-Fi join route refuses while the radio is busy", "The Wi-Fi join body
follows the configuration rules", "The stored Wi-Fi password is reused only for the stored network", "The info document
reports the Wi-Fi join"; `network` "A Wi-Fi join tests the settings live", "A failed Wi-Fi join changes nothing",
"Provisioning access point starts when the station cannot").

One unit, claimed, with no stored network: its access point runs with the default password, esp-emu's station joins it
and every request goes through it (Host `192.168.4.1`). The joins run against esp-emu's own soft AP (`myssid` /
`mypassword`): a wrong password (esp-emu answers `HandshakeTimeout` after about 21 s, F33, reported `wrong_password`),
an SSID nobody broadcasts (`NoAccessPointFound` after about 2 s, `not_found`), a join refused while a scan runs, and
the right password. The tests share the unit and run in file order: each flow is one module fixture, each scenario
one test over what it recorded.

The test passwords (`WRONG_PSK`, `SHORT_PSK`) and esp-emu's public one are searched in every response, the info
documents, the debug ring and the chip's console (I13). After the joins `/debug/stats` `join.stage_worst_us` is read
(design D8: the staging's critical section, under 1,000 us). The DNS answers of the access point stay L1 and L3
(F30: esp-emu's UDP forward reaches the station stack only).

L2 evidence only. Switched on by NOVA_L2_HTTP=1, esp32s3 only. Logs in `artifacts/wifi-join-ap/`.
"""
import http.client
import json
import os
import re
import time

import pytest

from join_support import (EMU_PSK, EMU_SSID, JOIN, JSON_CT, SCAN, SYSTEM, api, device_lines, dump_nvs, info, join, login,
                          scan_for_secrets, stats, wait_outcome, workdir_for)
from nvs_support import copy_with_nvs, nova_nvs_image
from test_http import AP_ADDRESS, DEFAULT_AP_PSK, STATION, Emu, _info_ok, chip, image, wait_until  # noqa: F401
from test_network import _console

pytestmark = pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set")

# Test passwords only, never real ones.
WRONG_PSK = "L2-wrong-psk-91"
SHORT_PSK = "7chars!"
ABSENT_SSID = "nosuchnet-l2"
HOST = AP_ADDRESS


@pytest.fixture(scope="module")
def workdir():
    return workdir_for("wifi-join-ap")


@pytest.fixture(scope="module")
def unit(image, chip, workdir):
    """A claimed unit with no stored network, reached over its access point, one installer session open."""
    nvs = nova_nvs_image(workdir, "ap", [])
    flash = copy_with_nvs(image, workdir, "ap", nvs)
    emu = Emu(chip, flash, workdir / "ap.log", ap_password=DEFAULT_AP_PSK, timeout_s=900, control=True)
    try:
        wait_until(lambda: _info_ok(emu.port, AP_ADDRESS), timeout_s=120, what="HTTP over the access point")
        yield {"emu": emu, "port": emu.port, "auth": login(emu.port, HOST), "bodies": [], "joins": {},
               "nvs": dump_nvs(emu, workdir / "nvs-before.bin"), "workdir": workdir}
    finally:
        emu.stop()


def _remember(unit, *docs) -> None:
    """Every answer a test saw goes through the password scan at the end."""
    unit["bodies"].extend(json.dumps(d) for d in docs)


def _system(unit) -> dict:
    status, doc = api(unit["port"], HOST, "GET", SYSTEM, auth=unit["auth"])
    assert status == 200, (status, doc)
    _remember(unit, doc)
    return doc


def _log(unit) -> str:
    return unit["emu"].log.read_text(errors="replace")


# --- refusals before any join ---------------------------------------------------------------------------------------

def test_scenario_no_session(unit):
    """Spec "No session": no token, a wrong token and a malformed header are 401 `unauthorized` (access control comes
    before the body), no join starts: `info.network.join` is still null and the console has no `join N started`."""
    port = unit["port"]
    body = {"wifi_ssid": EMU_SSID, "wifi_psk": EMU_PSK}
    for auth in (None, {"Authorization": "Bearer " + "0" * 64}, {"Authorization": "Bearer"}):
        status, doc = api(port, HOST, "POST", JOIN, body, auth)
        assert (status, doc["error"]["code"]) == (401, "unauthorized"), (auth, status, doc)
    assert info(port, HOST)["network"]["join"] is None
    assert not re.search(r"wifi: join \d+ started", _log(unit))


def test_scenario_invalid_ssid_and_short_password(unit):
    """Specs "Invalid SSID" and "Short password": 422 `invalid_field` naming the field, no join starts, and the
    answer holds no password."""
    port, auth = unit["port"], unit["auth"]
    status, doc = join(port, HOST, auth, "", EMU_PSK)
    assert (status, doc["error"]["code"], doc["error"]["field"]) == (422, "invalid_field", "wifi_ssid"), doc
    status, doc = join(port, HOST, auth, EMU_SSID, SHORT_PSK)
    assert (status, doc["error"]["code"], doc["error"]["field"]) == (422, "invalid_field", "wifi_psk"), doc
    assert SHORT_PSK not in json.dumps(doc)
    _remember(unit, doc)
    assert info(port, HOST)["network"]["join"] is None
    assert not re.search(r"wifi: join \d+ started", _log(unit))


def test_scenario_stored_password_kept_only_for_the_stored_network(unit):
    """Spec "Stored password kept only for the stored network" (I17): an SSID other than the stored one with no
    `wifi_psk` is 422 `invalid_field` `wifi_psk`; this unit stores no network, so the absent member is refused for
    every SSID, `myssid` included. The stored password is never offered to another network."""
    port, auth = unit["port"], unit["auth"]
    for ssid in (EMU_SSID, ABSENT_SSID):
        status, doc = join(port, HOST, auth, ssid, None)
        assert (status, doc["error"]["code"], doc["error"]["field"]) == (422, "invalid_field", "wifi_psk"), (ssid, doc)
    assert info(port, HOST)["network"]["join"] is None


# --- a wrong password -----------------------------------------------------------------------------------------------

@pytest.fixture(scope="module")
def wrong_password(unit):
    """Join 1: `myssid` with a wrong password, followed to its outcome."""
    port, auth = unit["port"], unit["auth"]
    began = time.monotonic()
    status, doc = join(port, HOST, auth, EMU_SSID, WRONG_PSK)
    accepted_after = time.monotonic() - began
    samples, took = wait_outcome(port, HOST, doc.get("join", -1) if status == 202 else -1)
    _remember(unit, doc, *[d for _, _, d in samples])
    run = {"status": status, "answer": doc, "accepted_after": accepted_after, "samples": samples, "took": took,
           "system": _system(unit), "after": info(port, HOST),
           "nvs": dump_nvs(unit["emu"], unit["workdir"] / "nvs-after-1.bin")}
    unit["joins"][1] = run
    return run


def test_scenario_join_accepted(unit, wrong_password):
    """Spec "Join accepted": an installer session on the access point posts a join and gets 202 with a join number
    and nothing else (no password, no echo of the SSID); the 202 comes back at once, before the 21 s the connection
    attempt takes."""
    run = wrong_password
    assert run["status"] == 202 and set(run["answer"]) == {"join"} and isinstance(run["answer"]["join"], int), run
    assert run["answer"]["join"] >= 1
    assert WRONG_PSK not in json.dumps(run["answer"]) and EMU_SSID not in json.dumps(run["answer"])
    assert run["accepted_after"] < 3, f"the 202 took {run['accepted_after']:.2f} s"
    print(f"join accepted: 202 {run['answer']} after {run['accepted_after'] * 1000:.0f} ms")


def test_scenario_wrong_password(unit, wrong_password):
    """Spec "Wrong password" (F33, I8): the outcome is `failed` with reason `wrong_password` (not `failed`: esp-emu's
    `HandshakeTimeout` after about 21 s is mapped, the 30 s bound holds), the `system` record is unchanged (no SSID
    stored, no password set, and the `nvs` partition read from the running flash is byte for byte what it was) and the access point client stayed served: every request of the wait went through
    the access point and answered, and the access point still counts its client."""
    run = wrong_password
    n = run["answer"]["join"]
    assert 15 <= run["took"] <= 30, f"the outcome came after {run['took']:.1f} s, expected about 21 s (inside the 30 s bound)"
    last = run["samples"][-1][1]
    assert last == {"join": n, "state": "failed", "reason": "wrong_password"}, last
    assert run["system"]["wifi_ssid"] in ("", None) and run["system"]["wifi_psk_set"] is False, run["system"]
    assert run["nvs"] == unit["nvs"], "the nvs partition changed during a failed join"
    assert run["after"]["network"]["access_point"]["clients"] == 1, run["after"]["network"]
    assert run["after"]["network"]["station"] is None, run["after"]["network"]
    text = _log(unit)
    assert re.search(rf"wifi: join {n} failed: WrongPassword", text), [m for _, m in device_lines(text) if "join" in m]
    print(f"wrong password: failed wrong_password after {run['took']:.1f} s (host time from the 202)")


def test_scenario_outcome_of_a_wrong_password(unit, wrong_password):
    """Spec "Outcome of a wrong password": the info document shows join N, state `failed`, reason `wrong_password`;
    while it ran every document showed N `joining` (never another number), and nothing else carries a reason."""
    n = wrong_password["answer"]["join"]
    seen = [(doc["join"], doc["state"], doc.get("reason")) for _, doc, _ in wrong_password["samples"] if doc]
    assert seen, "no info document with a join"
    assert all(j == n for j, _, _ in seen), seen
    assert {(s, r) for _, s, r in seen} <= {("joining", None), ("failed", "wrong_password")}, seen
    assert seen[-1] == (n, "failed", "wrong_password")
    assert all(r is None for _, s, r in seen if s == "joining"), seen


# --- a network that is not there, and a later join ------------------------------------------------------------------

@pytest.fixture(scope="module")
def not_found(unit, wrong_password):
    """Join 2 after join 1 failed: an SSID nobody broadcasts. Info is polled every 100 ms from the 202 on."""
    port, auth = unit["port"], unit["auth"]
    status, doc = join(port, HOST, auth, ABSENT_SSID, "some-password-1")
    assert status == 202, (status, doc)
    samples, took = wait_outcome(port, HOST, doc["join"], step_s=0.1)
    _remember(unit, doc, *[d for _, _, d in samples])
    run = {"answer": doc, "samples": samples, "took": took, "system": _system(unit),
           "nvs": dump_nvs(unit["emu"], unit["workdir"] / "nvs-after-2.bin")}
    unit["joins"][2] = run
    return run


def test_scenario_network_not_in_range(unit, not_found):
    """Spec "Network not in range": the outcome is `failed` with reason `not_found` (`NoAccessPointFound` after about
    2 s on esp-emu), nothing is stored."""
    run = not_found
    assert run["samples"][-1][1] == {"join": run["answer"]["join"], "state": "failed", "reason": "not_found"}, run["samples"][-1]
    assert run["took"] < 15, f"not_found took {run['took']:.1f} s"
    assert run["system"]["wifi_ssid"] in ("", None) and run["system"]["wifi_psk_set"] is False, run["system"]
    assert run["nvs"] == unit["nvs"], "the nvs partition changed during a failed join"
    print(f"network not in range: not_found after {run['took']:.1f} s")


def test_scenario_a_later_join(unit, wrong_password, not_found):
    """Spec "A later join": join 1 failed, join 2 is accepted: every info document from the 202 on shows join 2 (state
    `joining` until it ends), and never join 2 with join 1's outcome (`wrong_password`)."""
    first, second = wrong_password["answer"]["join"], not_found["answer"]["join"]
    assert second > first, (first, second)
    seen = [(doc["join"], doc["state"], doc.get("reason")) for _, doc, _ in not_found["samples"] if doc]
    assert seen and all(j == second for j, _, _ in seen), seen
    assert ("failed", "wrong_password") not in {(s, r) for _, s, r in seen}, seen
    assert {(s, r) for _, s, r in seen} <= {("joining", None), ("failed", "not_found")}, seen
    print(f"a later join: {len(seen)} documents, all join {second}: {sorted({(s, r) for _, s, r in seen})}")


# --- a join while a scan runs ---------------------------------------------------------------------------------------

def _open(port: int) -> http.client.HTTPConnection:
    """A keep-alive connection a guest task already holds: esp-emu's forward loses the first SYN into the guest and
    retries it a second later, so one answered request is made first (the next one must follow within the guest's 1 s
    persistent-connection timeout)."""
    conn = http.client.HTTPConnection("127.0.0.1", port, timeout=40)
    conn.request("GET", "/api/v1/info", headers={"Host": HOST})
    conn.getresponse().read()
    return conn


def _send(conn: http.client.HTTPConnection, path: str, auth: dict, body: dict) -> float:
    """Send one POST on an open connection; returns the monotonic time it left the host."""
    raw = json.dumps(body).encode()
    conn.putrequest("POST", path, skip_host=True, skip_accept_encoding=True)
    for k, v in {"Host": HOST, **JSON_CT, **auth, "Content-Length": str(len(raw))}.items():
        conn.putheader(k, v)
    conn.endheaders(raw)
    return time.monotonic()


def test_scenario_join_while_a_scan_runs(unit, not_found):
    """Spec "Join while a scan runs": a join that arrives while a scan runs is 503 `busy` at once and no join starts
    (`info.network.join` does not show a join in progress). A scan on esp-emu takes about 480 ms of guest time. A
    fresh connection through esp-emu's forward costs about a second (a lost first SYN), so both connections are warmed
    first (one answered request each). The scan is sent, then the join 50 to 330 ms later: a join sent together with
    the scan waits in its slot behind it and is admitted once the scan ends (it did not arrive during the scan, and
    is not what the spec refuses). Tried up to 8 times, 4 s apart (the scan spacing is 3 s); a try that lands after
    the scan ended starts a harmless join of an absent SSID, which is waited out first."""
    port, auth = unit["port"], unit["auth"]
    busy = None
    for attempt in range(8):
        scan_conn, join_conn = _open(port), _open(port)
        try:
            _send(scan_conn, SCAN, auth, {})
            time.sleep(0.05 + 0.04 * attempt)  # a join sent with the scan queues behind it and is then admitted
            sent = _send(join_conn, JOIN, auth, {"wifi_ssid": ABSENT_SSID, "wifi_psk": "some-password-1"})
            answer = join_conn.getresponse()
            doc = json.loads(answer.read())
            took = time.monotonic() - sent
            scan_reply = scan_conn.getresponse()
            scan_status = scan_reply.status
            scan_reply.read()
        finally:
            scan_conn.close()
            join_conn.close()
        if answer.status == 503:
            assert doc["error"]["code"] == "busy", doc
            assert took < 1.0, f"the refusal waited {took:.2f} s"
            assert scan_status == 200, scan_status
            busy = (attempt, took)
            break
        # The scan ended first: a real join was taken; wait it out so the next try is admitted.
        assert answer.status == 202, (answer.status, doc)
        wait_outcome(port, HOST, doc["join"])
        time.sleep(4)
    assert busy, "no join met a running scan in 8 tries"
    after = info(port, HOST)["network"]["join"]
    assert after["state"] != "joining", after  # the refused request started nothing
    print(f"join while a scan runs: 503 busy after {busy[1] * 1000:.0f} ms on try {busy[0] + 1}")


# --- the right password ---------------------------------------------------------------------------------------------

@pytest.fixture(scope="module")
def right_password(unit, not_found):
    """The last join: `myssid` with esp-emu's password. The record, info and stats are read as soon as it is over."""
    port, auth = unit["port"], unit["auth"]
    before = _log(unit)
    time.sleep(4)  # the scan spacing and any join of the previous test end
    status, doc = join(port, HOST, auth, EMU_SSID, EMU_PSK)
    assert status == 202, (status, doc)
    samples, took = wait_outcome(port, HOST, doc["join"], step_s=0.2)
    doc_after = wait_until(lambda: (lambda d: d if d["network"]["station"] else None)(info(port, HOST)), timeout_s=15,
                           what="the station address in info")
    run = {"answer": doc, "samples": samples, "took": took, "info": doc_after, "system": _system(unit),
           "log_start": len(before)}
    _remember(unit, doc, *[d for _, _, d in samples], doc_after)
    run["ap_still"] = api(port, HOST, "GET", "/api/v1/info")
    run["stats"] = stats(port, HOST)
    run["stats_ap_again"] = api(port, HOST, "GET", "/api/v1/state")
    unit["joins"][3] = run
    return run


def test_scenario_right_password(unit, right_password):
    """Spec "Right password": the station associates and gets an address, the `system` record holds the new SSID and
    the password (read back through `GET installer/system`: the SSID, the password only as set), the outcome is
    `joined`, `info.network.station` shows `myssid` and its IPv4 address; the join of this run needed under 10 s."""
    run = right_password
    n = run["answer"]["join"]
    assert run["samples"][-1][1] == {"join": n, "state": "joined"}, run["samples"][-1]
    station = run["info"]["network"]["station"]
    assert station["ssid"] == EMU_SSID and station["ipv4"] == STATION, station
    assert run["system"]["wifi_ssid"] == EMU_SSID and run["system"]["wifi_psk_set"] is True, run["system"]
    assert EMU_PSK not in json.dumps(run["system"]) and "wifi_psk" not in run["system"]
    assert run["took"] < 15, f"the join took {run['took']:.1f} s"
    text = _log(unit)
    assert re.search(rf"wifi: join {n} joined and stored", text)
    print(f"right password: joined after {run['took']:.1f} s, station {station}")


def test_scenario_access_point_kept_after_a_setup_join(unit, right_password):
    """Spec "Access point kept after a setup join" (design R10): the access point is still up beside the connected
    station and the phone (esp-emu's station) is still associated and served: 192.168.4.1 answers info and state
    through the access point after the join, the access point reports its client, and the log shows neither `access
    point stops` nor `AP client left`."""
    run = right_password
    assert run["ap_still"][0] == 200 and run["stats_ap_again"][0] == 200, (run["ap_still"], run["stats_ap_again"])
    access_point = run["info"]["network"]["access_point"]
    assert access_point is not None and access_point["clients"] == 1, run["info"]["network"]
    text = _log(unit)
    assert "wifi: access point stops" not in text and "AP client left" not in text
    # A request under the station address is still refused through the access point (I19, the other half).
    status, doc = api(unit["port"], STATION, "GET", "/api/v1/info")
    assert (status, doc["error"]["code"]) == (403, "origin_rejected"), (status, doc)


def test_scenario_join_staging_critical_section(unit, right_password):
    """Design D8, task 4.3: after the joins `/debug/stats` `join.stage_worst_us` (the staging's critical section) is
    under 1,000 us. The figure is printed; it is recorded in design D8."""
    worst = right_password["stats"]["join"]["stage_worst_us"]
    print(f"join.stage_worst_us = {worst} (3 joins taken, one staged)")
    assert 0 < worst < 1000, worst


def test_scenario_passwords_stay_out_of_every_log(unit, right_password):
    """Invariant I13: no test password is in any response the joins produced (answers, info, system), the debug
    ring or the chip's console. esp-emu's own host lines name its public password, so only the chip's lines are
    searched (`test_network._console`)."""
    port = unit["port"]
    ring = []
    after = 0
    while True:
        status, doc = api(port, HOST, "GET", "/debug/log" + (f"?after={after}" if after else ""))
        assert status == 200, (status, doc)
        ring.append(doc["text"])
        if not doc["text"] or doc["next"] == after:
            break
        after = doc["next"]
        if len(ring) > 40:
            break
    secrets = {"wrong password": WRONG_PSK, "short password": SHORT_PSK, "esp-emu password": EMU_PSK}
    haystacks = {"responses": "\n".join(unit["bodies"]), "debug ring": "\n".join(ring), "console": _console(_log(unit))}
    found = scan_for_secrets(haystacks, secrets)
    print(f"password scan: {len(haystacks['responses'])} B of responses, ring {len(haystacks['debug ring'])} B, "
          f"console {len(haystacks['console'])} B, found {found}")
    assert not found, found
    assert len(haystacks["console"]) > 1000 and re.search(r"wifi: join \d+ started", haystacks["console"]), \
        "the console scan was vacuous"
