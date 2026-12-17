"""Helpers of the Wi-Fi join tests (change m1-setup-network, group 4): `test_captive.py`, `test_wifi_join_ap.py`,
`test_wifi_join_station.py`, `test_setup_restart.py`. L2 evidence only: esp-emu's Wi-Fi and network model, never a
radio.

Everything goes through the host's `hostfwd` of esp-emu: through Nova's access point while esp-emu's station is
associated to it (Host `192.168.4.1`), through Nova's station otherwise (Host `10.0.2.2`). esp-emu's own soft AP is
`myssid` / `mypassword` (its public defaults).
"""
import http.client
import json
import os
import re
import shutil
import time
from pathlib import Path

from nvs_support import TEST_PIN, nvs_row
from test_http import http_request_retry

JSON_CT = {"Content-Type": "application/json"}
JOIN = "/api/v1/installer/wifi-join"
SCAN = "/api/v1/installer/wifi-scan"
SYSTEM = "/api/v1/installer/system"
EMU_SSID, EMU_PSK = "myssid", "mypassword"
BANNER = "nova-esp32 "
# The longest a join reports its outcome after the hand-off (design D5: 1 + 2 + 30 + 15 + 5 + 10 s).
JOIN_BOUND_S = 63
# Device log lines: `<ms> INFO  <target>: <message>`.
DEVICE_LINE = re.compile(r"^\s*(\d+) +(?:INFO|WARN|ERROR) +[\w:]+: (.*)$")


def login(port: int, host: str) -> dict:
    status, _, doc = http_request_retry(port, "POST", "/api/v1/auth/login", host=host, headers=JSON_CT,
                                        body=json.dumps({"pin": TEST_PIN}).encode(), timeout=30)
    assert status == 200, (status, doc)
    return {"Authorization": f"Bearer {doc['token']}"}


def api(port: int, host: str, method: str, path: str, body: dict | None = None, auth: dict | None = None,
        timeout: float = 30):
    """(status, document) of one request; a body is JSON. Retried while the connection is refused."""
    raw = b"" if body is None else json.dumps(body).encode()
    headers = {**(JSON_CT if method in ("POST", "PUT") else {}), **(auth or {})}
    status, _, doc = http_request_retry(port, method, path, host=host, headers=headers, body=raw, timeout=timeout)
    return status, doc


def join(port: int, host: str, auth: dict | None, ssid: str, psk: str | None, timeout: float = 30):
    body = {"wifi_ssid": ssid, **({} if psk is None else {"wifi_psk": psk})}
    return api(port, host, "POST", JOIN, body, auth, timeout)


def info(port: int, host: str, timeout: float = 30) -> dict:
    status, doc = api(port, host, "GET", "/api/v1/info", timeout=timeout)
    assert status == 200, (status, doc)
    return doc


def wait_outcome(port: int, host: str, n: int, *, timeout_s: float = JOIN_BOUND_S + 10, step_s: float = 0.25):
    """Poll `info` until join `n` is `joined` or `failed`. Returns (samples, seconds): every `network.join` document
    seen, in order, with the host's seconds since the call, and the seconds of the outcome. A request that fails on
    the network (the station leaves its network for a moment) is skipped."""
    began = time.monotonic()
    samples = []
    while time.monotonic() - began < timeout_s:
        try:
            doc = info(port, host, timeout=6)
        except (OSError, AssertionError, http.client.HTTPException, json.JSONDecodeError):
            time.sleep(step_s)
            continue
        join_doc = doc["network"]["join"]
        samples.append((time.monotonic() - began, join_doc, doc))
        if join_doc and join_doc["join"] == n and join_doc["state"] in ("joined", "failed"):
            return samples, time.monotonic() - began
        time.sleep(step_s)
    raise AssertionError(f"join {n} has no outcome after {timeout_s:.0f} s; last: {samples[-1][1:] if samples else None}")


def device_lines(text: str) -> list[tuple[int, str]]:
    return [(int(m[1]), m[2]) for line in text.splitlines() if (m := DEVICE_LINE.match(line))]


def line_ms(text: str, pattern: str, after_ms: int = -1) -> int:
    """Device ms of the first firmware line matching `pattern` (a regex) later than `after_ms`."""
    for ms, msg in device_lines(text):
        if ms > after_ms and re.search(pattern, msg):
            return ms
    raise AssertionError(f"`{pattern}` not in the console after {after_ms} ms:\n"
                         + "\n".join(f"{ms} {m}" for ms, m in device_lines(text) if "wifi" in m or "net:" in m)[-3000:])


def after_last_boot(text: str) -> str:
    return text[text.rfind(BANNER):]


def stats(port: int, host: str) -> dict:
    status, doc = api(port, host, "GET", "/debug/stats")
    assert status == 200, (status, doc)
    return doc


def scan_for_secrets(haystacks: dict[str, str], secrets: dict[str, str]) -> list[tuple[str, str]]:
    return [(where, name) for where, text in haystacks.items() for name, secret in secrets.items() if secret in text]


def workdir_for(name: str) -> Path:
    base = Path(os.environ.get("NOVA_L2_ARTIFACTS", Path(__file__).parent / "artifacts")) / name
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    return base



def dump_nvs(emu, out: Path) -> bytes:
    """The `nvs` partition as the running firmware sees it (esp-emu `read-region`; the emulator needs `control=True`)."""
    offset, size = nvs_row()
    return emu.read_region(offset, size, out)
