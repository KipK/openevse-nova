"""Helpers of the L2 tests of the readings over HTTP (change `m3-http-inputs`, group 4): the input token, one report,
the choice of the sources, a report whose body is held, and a publisher with the interface of `shedding_support.Pub`, so
that the house plant and the scenarios written for a meter over MQTT run with the same meter over HTTP.

L2 only: esp-emu's clock and network. Nothing here is hardware evidence.
"""
import json
import re
import socket
import time

from console_support import JSON, api
from mqtt_support import MEASUREMENTS, put_resource
from nvs_support import TEST_PIN
from shedding_support import L1, L2, L3, LIMIT, POWER, SIGNAL, VOLT, Pub
from test_http import STATION, http_request

METER = "/api/v1/inputs/measurements"
CAR = "/api/v1/inputs/vehicle"
TOKEN = "/api/v1/installer/input-token"
VEHICLE = "/api/v1/installer/vehicle"
BATTERY = "nova/meter/battery_power"
# The member of a meter report for each topic of the helpers.
FIELDS = {POWER: "grid_power_w", L1: "grid_current_l1_a", L2: "grid_current_l2_a", L3: "grid_current_l3_a",
          VOLT: "grid_voltage_v", LIMIT: "grid_power_limit_w", BATTERY: "battery_power_w", SIGNAL: "grid_overrun"}
# The overrun signal is a boolean over HTTP, ON or OFF on its topic.
BOOLEANS = {"ON": "true", "OFF": "false"}
OK = (200, {"accepted": True})


def token_status(unit) -> bool:
    status, doc = api(unit, "GET", TOKEN, session=True)
    assert status == 200 and set(doc) == {"configured"}, (status, doc)
    return doc["configured"]


def issue(unit) -> str:
    """A new token (it replaces the one before), kept in `unit["token"]`. Retried until the image is marked valid."""
    deadline = time.monotonic() + 120
    while True:
        status, doc = api(unit, "POST", TOKEN, {"action": "issue", "current_pin": TEST_PIN}, session=True, timeout=30)
        if status == 409 and doc["error"]["code"] == "image_not_confirmed" and time.monotonic() < deadline:
            time.sleep(2)
            continue
        assert status == 200 and re.fullmatch("[0-9a-f]{64}", doc["token"]), status
        unit["token"] = doc["token"]
        return doc["token"]


def revoke(unit) -> None:
    answer = api(unit, "POST", TOKEN, {"action": "revoke", "current_pin": TEST_PIN}, session=True, timeout=30)
    assert answer == (200, {"configured": False}), answer


def report(unit, body, path: str = METER, token: str | None = None) -> tuple[int, dict | None]:
    """One report on its own connection, with the token of `unit` unless one is given."""
    status, _, doc = http_request(unit["port"], "POST", path,
                                  headers={**JSON, "Authorization": f"Bearer {token or unit['token']}"},
                                  body=body if isinstance(body, bytes) else json.dumps(body).encode(), timeout=10)
    return status, doc


def code(answer: tuple[int, dict | None]) -> tuple[int, str]:
    """`(status, error code)`."""
    return answer[0], ((answer[1] or {}).get("error") or {}).get("code", "")


def sources(unit, http: tuple[str, ...], **topics) -> dict:
    """The measurement inputs of `http` over HTTP, each of `topics` (`grid_power_topic=...`) over MQTT, no other."""
    none = dict.fromkeys(("grid_power_topic", "grid_current_l1_topic", "grid_current_l2_topic", "grid_current_l3_topic",
                          "grid_voltage_topic", "grid_power_limit_topic", "battery_power_topic", "solar_power_topic"), "")
    return put_resource(unit, MEASUREMENTS, {**none, "use_retained": False, "http_inputs": list(http), **topics})


class HttpPub:
    """`shedding_support.Pub` over HTTP: a value sent on a topic of `FIELDS` is a report of its member, accepted. The
    topics of `over_mqtt` go to `mqtt`."""

    def __init__(self, unit, mqtt: Pub | None = None, over_mqtt: tuple[str, ...] = ()):
        self.unit, self.mqtt, self.over_mqtt = unit, mqtt, over_mqtt

    def send(self, topic: str, payload, retain: bool = False) -> None:
        if topic in self.over_mqtt:
            self.mqtt.send(topic, payload, retain)
            return
        assert not retain, "nothing is retained over HTTP"
        if topic == SIGNAL:
            payload = BOOLEANS.get(payload, payload)
        answer = report(self.unit, f'{{"{FIELDS[topic]}":{payload}}}'.encode())
        assert answer == OK, (topic, payload, answer)


class HeldReport:
    """A report whose headers and first byte are sent now and whose body ends with `finish()`, at most 5 s later (the
    bound of a request). Nova has admitted it once the constructor returns."""

    def __init__(self, unit, body: dict, path: str = METER, token: str | None = None):
        self.raw = json.dumps(body).encode()
        head = (f"POST {path} HTTP/1.1\r\nHost: {STATION}\r\nContent-Type: application/json\r\n"
                f"Authorization: Bearer {token or unit['token']}\r\nContent-Length: {len(self.raw)}\r\n\r\n")
        self.sock = socket.create_connection(("127.0.0.1", unit["port"]), timeout=10)
        self.sock.sendall(head.encode() + self.raw[:1])
        self.since = time.monotonic()
        time.sleep(0.5)

    def finish(self) -> tuple[int, dict | None]:
        """The answer, read until Nova closes."""
        held_s = time.monotonic() - self.since
        with self.sock:
            self.sock.sendall(self.raw[1:])
            got = b""
            try:
                while chunk := self.sock.recv(4096):
                    got += chunk
            except ConnectionResetError:
                pass
        head, _, body = got.partition(b"\r\n\r\n")
        assert head.startswith(b"HTTP/1.1 "), f"no answer to a report held {held_s:.1f} s: {got!r}"
        return int(head.split()[1]), json.loads(body) if body else None
