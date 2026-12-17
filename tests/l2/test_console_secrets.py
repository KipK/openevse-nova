"""L2: the console never shows a secret (change m1-debug-console, task 5.4; spec `debug-console` "Console never reveals
secrets", scenarios "Secrets entered while the console is read" and "Text typed into the command box"; design D7).

Chain: the unit of `test_console.py` without a credentials record (an unclaimed unit, not commissioned), the simulator
behind nova-rapi-relay, esp-emu. A stream client without a token (`ConsoleReader`) is subscribed from before the first
request to the end and keeps every line. While it reads: the first claim, a wrong-PIN login, a login, the console
toggle and commands, a refused command `123456 hello`, a PIN change, a second login, a system PUT with a Wi-Fi
passphrase and an AP-password PUT. Then every PIN, the wrong PIN, both session tokens (whole, and their first and last
eight characters), both passphrases, `123456` and the word typed after it are searched in: every console line the
reader received, every answer of the console routes, `GET /debug/log` (the ring, all its pages) and the esp-emu console
output (`emu.log`), each with the time fields removed so that a millisecond count cannot match a short secret.

What this proves is that the paths of this firmware at this tree, run against the emulated chain, print none of them;
the call-site scan of design D7 (L1) is the tripwire for the rest. The classic ESP32 and other radios' logs are L3.
Switched on by NOVA_L2_HTTP=1 and NOVA_L2_CONTROL=1, esp32s3 only. Logs in `artifacts/console-secrets/`.
"""
import json
import os
import re
import time

import pytest

from console_support import JSON, ConsoleReader, api, command, emu_log, toggle, without_timestamps
from test_console import _chain, _debug_log
from test_http import http_request, wait_until

pytestmark = [
    pytest.mark.skipif(os.environ.get("NOVA_L2_HTTP") != "1", reason="NOVA_L2_HTTP not set"),
    pytest.mark.skipif(os.environ.get("NOVA_L2_CONTROL") != "1", reason="NOVA_L2_CONTROL not set"),
]

FIRST_PIN, WRONG_PIN, NEW_PIN = "Zq7Xr2m9", "Hv9u1Lb6", "Wd3k8Ty5"
WIFI_PSK, AP_PSK = "psk-Rz4n8Qe2", "ap-Gm6c1Xs7"
TYPED = "123456 hello"


@pytest.fixture(scope="module")
def fresh():
    yield from _chain("console-secrets", False)


def _post(unit, path: str, body: dict, token: str | None = None):
    headers = {**JSON, **({"Authorization": f"Bearer {token}"} if token else {})}
    status, _, doc = http_request(unit["port"], "POST", path, headers=headers, body=json.dumps(body).encode(), timeout=30)
    return status, doc


def _session(unit, pin: str) -> str:
    status, doc = _post(unit, "/api/v1/auth/login", {"pin": pin})
    assert status == 200, (status, doc)
    unit["auth"] = {"Authorization": f"Bearer {doc['token']}"}
    return doc["token"]


def _join_outcome(unit, n: int) -> bool:
    """True once join `n` has ended; it must have ended `wrong_password` (esp-emu's network has another password)."""
    status, _, doc = http_request(unit["port"], "GET", "/api/v1/info", timeout=10)
    join = doc["network"]["join"] if status == 200 else None
    if not join or join["join"] != n or join["state"] == "joining":
        return False
    assert join == {"join": n, "state": "failed", "reason": "wrong_password"}, join
    return True


def _pieces(token: str) -> list[str]:
    return [token, token[:8], token[-8:]]


def test_scenario_secrets_entered_while_the_console_is_read(fresh):
    """Claim, login, PIN change, system PUT with a PSK, AP-password PUT and a refused `123456 hello`, while a
    subscriber without a token receives console messages: none of the secrets is in any console message, any
    command answer, the ring or the esp-emu console, and the refusal shows no typed text."""
    unit = fresh
    reader = ConsoleReader(unit["port"])
    reader.start()
    answers: list[str] = []  # what the console routes said: the answers of command and toggle, whole
    try:
        wait_until(lambda: reader.message_count() > 0, timeout_s=20, what="the first console message")
        status, doc = _post(unit, "/api/v1/auth/pin", {"new_pin": FIRST_PIN})
        assert (status, doc) == (200, {}), (status, doc)
        status, doc = _post(unit, "/api/v1/auth/login", {"pin": WRONG_PIN})
        assert (status, doc["error"]["code"]) == (401, "wrong_pin"), (status, doc)
        first = _session(unit, FIRST_PIN)
        toggle(unit, True)
        for text in ("$GE", TYPED, "$FF G 0"):
            status, doc = command(unit, text)
            answers.append(json.dumps(doc))
            print(f"`{text if text != TYPED else '<typed text>'}`: {status} {doc.get('error') or doc.get('outcome')}")
            if text == TYPED:
                assert (status, doc["error"]["code"]) == (422, "command_refused"), (status, doc)
        status, doc = _post(unit, "/api/v1/auth/pin", {"new_pin": NEW_PIN, "current_pin": FIRST_PIN}, first)
        assert (status, doc) == (200, {}), (status, doc)
        second = _session(unit, NEW_PIN)
        status, system = api(unit, "GET", "/api/v1/installer/system", session=True)
        assert status == 200, (status, system)
        # The passphrase goes in through the join (a system PUT carries no Wi-Fi field since m1-setup-network, I13):
        # esp-emu's `myssid` refuses it, so the join runs the whole way to `wrong_password` (about 21 s), with the
        # passphrase in the mailbox, the driver and the answer paths, and the station is back on its network after.
        status, doc = api(unit, "POST", "/api/v1/installer/wifi-join", {"wifi_ssid": "myssid", "wifi_psk": WIFI_PSK},
                          session=True)
        assert status == 202, (status, doc)
        answers.append(json.dumps(doc))
        wait_until(lambda: _join_outcome(unit, doc["join"]), timeout_s=90, what="the join's outcome", step_s=1.0)
        status, doc = api(unit, "PUT", "/api/v1/installer/system",
                          {k: system[k] for k in ("hostname", "sntp_server", "extra_host_names", "nominal_voltage_mv")},
                          session=True)
        assert (status, doc) == (200, {"restart_required": True}), (status, doc)
        status, doc = api(unit, "PUT", "/api/v1/installer/ap-password", {"ap_psk": AP_PSK}, session=True)
        assert (status, doc) == (200, {"restart_required": True}), (status, doc)
        toggle(unit, True)
        status, doc = command(unit, "$GE")
        answers.append(json.dumps(doc))
        assert (status, doc["outcome"]) == (200, "ok"), (status, doc)
        status, doc = command(unit, TYPED)
        answers.append(json.dumps(doc))
        assert status == 422, (status, doc)
        time.sleep(4)  # the console output drains asynchronously
        reader.check()
    finally:
        reader.stop()

    stream = "\n".join(line for _, line in reader.lines)
    ring = "\n".join(_debug_log(unit["port"])[1])
    haystacks = {"stream": stream, "answers": "\n".join(answers), "ring": ring, "esp-emu console": emu_log(unit)}
    secrets = {"first PIN": FIRST_PIN, "wrong PIN": WRONG_PIN, "new PIN": NEW_PIN, "Wi-Fi passphrase": WIFI_PSK,
               "AP password": AP_PSK, "typed digits": "123456", "typed word": "hello"}
    for n, token in enumerate((first, second), 1):
        for i, piece in enumerate(_pieces(token)):
            secrets[f"token {n} ({('whole', 'first 8', 'last 8')[i]})"] = piece
    found = [(where, name) for where, text in haystacks.items() for name, secret in secrets.items()
             if secret in without_timestamps(text)]
    print(f"stream: {len(reader.lines)} lines in {len(reader.messages)} messages, {len(stream)} B; "
          f"ring {len(ring)} B; emu console {len(haystacks['esp-emu console'])} B; answers {len(answers)}")
    assert not found, f"secrets found: {found}"
    # The searches were not vacuous: the stream held the frames, the refusals (with their command code only, or
    # nothing) and the toggle's changes.
    assert re.search(r"rapi: \d+ TX \$GG ", stream), "the stream held no RAPI frame"
    assert re.search(r"console: #\d+ installer refused [a-z_]+ ?$", stream, re.M), \
        "the refusal of the typed text is not on the stream as `refused <reason>` with nothing after it"
    assert re.search(r"console: #\d+ installer refused forbidden \$FF$", stream, re.M), "no refusal with its command code"
    assert "console: rapi_console on (installer)" in stream
