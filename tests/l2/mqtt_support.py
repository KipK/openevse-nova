"""Helpers of the MQTT L2 tests (change m2-mqtt-client, group 6): a Mosquitto broker on the host, started and stopped
by the tests with `docker`, the way the simulator is; publishing and observing through `docker exec mosquitto_pub` and
`mosquitto_sub`; and the installer MQTT and measurements resources of the unit.

The broker is `eclipse-mosquitto` pinned by digest (`MOSQUITTO_IMAGE`; `NOVA_L2_MQTT_IMAGE` overrides it). Its port is
mapped to a free port of 127.0.0.1 and the unit reaches it at `10.0.2.1:<port>`: esp-emu's user-mode network carries
traffic to the gateway address to 127.0.0.1 of the host (tests/l2/README.md, SNTP). Every broker has its own
container, so retained messages never leak from one test to the next, and an auth or a restart never touches another
test. The containers carry the labels `nova-l2=mqtt` and, under `ci-run.sh`, `nova-l2-run=$NOVA_L2_RUN_ID`: the script
removes the ones of its own run that a killed test left behind.

L2 evidence only: esp-emu's network, a Mosquitto in Docker. Nothing here is hardware (L3 group 9).
"""
import contextlib
import os
import re
import socket
import subprocess
import threading
import time
import uuid
from pathlib import Path

from console_support import api
from ports import free_port as _free_port
from test_http import wait_until

# eclipse-mosquitto 2.1.4, the `2` tag resolved on 2026-12-19. The tag moves; the digest does not.
MOSQUITTO_IMAGE = os.environ.get(
    "NOVA_L2_MQTT_IMAGE",
    "eclipse-mosquitto@sha256:fa12172a051310efe5bcb7a6a11b77bd5faacb82cbacd7742aa758bf024fd8e4")
GATEWAY = "10.0.2.1"
LABEL = "nova-l2=mqtt"
RUN_LABEL = ["--label", f"nova-l2-run={os.environ['NOVA_L2_RUN_ID']}"] if os.environ.get("NOVA_L2_RUN_ID") else []
# Bench credentials of the L2 broker, never a real one.
USER, PASSWORD = "nova", "l2-broker-Pw4"
MQTT = "/api/v1/installer/mqtt"
MEASUREMENTS = "/api/v1/installer/measurements"
BASE = "nova/l2"
CLIENT_ID = "nova-l2"
TOPICS = {
    "grid_power_topic": "nova/meter/grid_power",
    "grid_current_l1_topic": "nova/meter/grid_current_l1",
    "grid_current_l2_topic": "nova/meter/grid_current_l2",
    "grid_current_l3_topic": "nova/meter/grid_current_l3",
    "grid_voltage_topic": "nova/meter/grid_voltage",
}
# The fields of `PUT installer/measurements`; every other field of `settings` is the connection's (`PUT installer/mqtt`).
MEASUREMENT_FIELDS = (*TOPICS, "grid_power_limit_topic", "battery_power_topic", "solar_power_topic",
                      "grid_overrun_topic", "grid_overrun_delay_s", "use_retained")
# The keys of `readings`, in the order of the topics above.
QUANTITIES = ["grid_power", "grid_current_l1", "grid_current_l2", "grid_current_l3", "grid_voltage"]
STATE_LINE = re.compile(r"^\s*(\d+) +\w+ +[\w:]+: mqtt: (\w+)$", re.M)
# The main stack's high-water mark, logged every 10 s (`stack.rs`); the bound of test_image_validity.py, 75 % of the
# classic chip's 32 KB floor. MQTT adds main-stack paths (the session future built by `try_box_with`, the settings
# copy, minimq's decoder, the PUT's parse and staging): its tests check it too (final safety review S1).
STACK_LINE = re.compile(r"^\s*(\d+) INFO\s+nova_esp32::stack: STACK main high-water: (\d+) of", re.M)
STACK_BOUND = 24_576


class Broker:
    """One Mosquitto container. `auth` makes it refuse anonymous clients (`user` / `password`, `USER` / `PASSWORD` by
    default, a password file built inside the container); `config_extra` adds lines to its configuration. Use as a
    context manager. `tls`, a chain and its key, adds a second listener on `tls_port`, TLS 1.3 only. `cpus` caps the
    container's CPU (`docker run --cpus`): publishers run with `docker exec` inside it, so a flood cannot take the cores
    esp-emu needs to keep its pace."""

    def __init__(self, auth: bool = False, config_extra: str = "", user: str = USER, password: str = PASSWORD,
                 cpus: float | None = None, persistence: bool = False, tls: tuple[Path, Path] | None = None):
        self.auth = auth
        self.persistence = persistence
        self.cpus = cpus
        self.port = _free_port()
        self.tls = tls
        self.tls_port = _free_port() if tls else None
        self.name = f"nova-l2-mqtt-{uuid.uuid4().hex[:8]}"
        self.user, self.password = (user, password) if auth else ("", "")
        self._config_extra = config_extra
        self._dir = None

    # --- lifecycle ---------------------------------------------------------------------------------------------
    def __enter__(self) -> "Broker":
        try:
            return self._start()
        except BaseException:
            self.close()  # no container or temp directory is left behind by a start that failed half way
            raise

    def _start(self) -> "Broker":
        import tempfile
        self._dir = tempfile.TemporaryDirectory(prefix="nova-l2-mosquitto-")
        conf = Path(self._dir.name) / "mosquitto.conf"
        for file, name in zip(self.tls or (), ("chain.pem", "key.pem")):
            copy = Path(self._dir.name) / name
            copy.write_bytes(file.read_bytes())
            copy.chmod(0o644)  # mosquitto drops to its own user
        conf.write_text("\n".join([
            "listener 1883 0.0.0.0", f"allow_anonymous {'false' if self.auth else 'true'}",
            *(["password_file /tmp/pw"] if self.auth else []),
            *(["persistence true", "persistence_location /mosquitto/data/"] if self.persistence else
              ["persistence false"]),
            "log_type error", "log_type warning", "log_type notice", "log_type information", self._config_extra,
            *(["listener 8883 0.0.0.0", "tls_version tlsv1.3", "certfile /mosquitto/config/chain.pem",
               "keyfile /mosquitto/config/key.pem"] if self.tls else []), ""]))
        # The password file is built inside the container: mosquitto drops to its own user and must own it.
        entry = (["--entrypoint", "sh", MOSQUITTO_IMAGE, "-c",
                  f"mosquitto_passwd -c -b /tmp/pw {self.user} {self.password} >/dev/null && chown mosquitto /tmp/pw && "
                  "exec mosquitto -c /mosquitto/config/mosquitto.conf"] if self.auth else [MOSQUITTO_IMAGE])
        subprocess.run(["docker", "run", "-d", "--name", self.name, "--label", LABEL, *RUN_LABEL, "-p", f"127.0.0.1:{self.port}:1883",
                        *(["-p", f"127.0.0.1:{self.tls_port}:8883"] if self.tls else []),
                        *(["--cpus", str(self.cpus)] if self.cpus else []),
                        *(v for file in Path(self._dir.name).iterdir() for v in ("-v", f"{file}:/mosquitto/config/{file.name}:ro")), *entry],
                       check=True, capture_output=True, timeout=180)
        self._wait_ready()
        return self

    def __exit__(self, *exc) -> None:
        self.close()

    def close(self) -> None:
        subprocess.run(["docker", "rm", "-f", self.name], capture_output=True, timeout=60)
        if self._dir is not None:
            self._dir.cleanup()
            self._dir = None

    def _wait_ready(self) -> None:
        deadline = time.monotonic() + 30
        while True:
            done = subprocess.run(["docker", "exec", self.name, "mosquitto_pub", *self._auth(), "-t", "l2/ready", "-m", "1"],
                                  capture_output=True, timeout=30)
            if done.returncode == 0:
                return
            assert time.monotonic() < deadline, f"the broker did not come up: {self.logs()[-600:]}"
            time.sleep(0.3)

    def stop(self) -> None:
        """The broker goes away (SIGTERM, connections closed). Its retained messages are gone after `resume()`, unless
        it was made with `persistence`."""
        subprocess.run(["docker", "stop", "-t", "5", self.name], check=True, capture_output=True, timeout=60)

    def resume(self) -> None:
        subprocess.run(["docker", "start", self.name], check=True, capture_output=True, timeout=60)
        self._wait_ready()

    def logs(self) -> str:
        """The container's log with Docker's host-time stamp in front of each line."""
        done = subprocess.run(["docker", "logs", "-t", self.name], capture_output=True, timeout=60)
        return (done.stdout + done.stderr).decode(errors="replace")

    # --- clients -----------------------------------------------------------------------------------------------
    def _auth(self) -> list[str]:
        return ["-u", self.user, "-P", self.password] if self.auth else []

    def publish(self, topic: str, payload: bytes | str, retain: bool = False) -> None:
        """One message through `docker exec mosquitto_pub`; the payload goes in on stdin, so any bytes are allowed."""
        data = payload.encode() if isinstance(payload, str) else payload
        subprocess.run(["docker", "exec", "-i", self.name, "mosquitto_pub", *self._auth(), "-t", topic, "-s",
                        *(["-r"] if retain else [])], input=data, check=True, capture_output=True, timeout=30)

    def subscribe(self, topic_filter: str) -> "Subscriber":
        return Subscriber(self, topic_filter)

    def retained(self, topic: str, wait_s: float = 3.0) -> str | None:
        """The retained message of `topic` as a fresh subscriber receives it (the broker sets the retain flag only on
        messages it replays from its store), or None. A live message (retain flag 0) that arrives meanwhile is ignored."""
        with self.subscribe(topic) as sub:
            time.sleep(wait_s)
            got = [m for m in sub.messages if m.topic == topic and m.retain]
        return got[-1].payload if got else None

    def connections(self) -> list[tuple[float, str]]:
        """`(host epoch seconds, line)` of every `New client connected` line of the broker log; the line ends with the
        protocol, clean session and keepalive, e.g. `(p5, c1, k30)`."""
        return self.log_lines("New client connected")

    def log_lines(self, needle: str) -> list[tuple[float, str]]:
        return [(_stamp(line), line) for line in self.logs().splitlines() if needle in line]


def _stamp(line: str) -> float:
    """Host epoch seconds of a `docker logs -t` line (RFC 3339 with nanoseconds)."""
    from datetime import datetime, timezone
    head = line.split(" ", 1)[0]
    base, frac = head.rstrip("Z").split(".")
    return datetime.strptime(base, "%Y-%m-%dT%H:%M:%S").replace(tzinfo=timezone.utc).timestamp() + float("0." + frac)


class Message:
    def __init__(self, at: float, retain: bool, topic: str, payload: str):
        self.at, self.retain, self.topic, self.payload = at, retain, topic, payload

    def __repr__(self) -> str:
        return f"Message({self.at:.1f}, retain={self.retain}, {self.topic}={self.payload[:40]!r})"


class Subscriber:
    """`mosquitto_sub` inside the broker's container, read by a thread: every message with its host receive time
    (`time.monotonic()`) and the retain flag the broker set. Its subscription is active when the constructor returns
    (a probe message on a private topic has come back through it)."""

    def __init__(self, broker: Broker, topic_filter: str):
        self.broker = broker
        self.messages: list[Message] = []
        self._lock = threading.Lock()
        sync = f"l2/sync/{uuid.uuid4().hex[:8]}"
        self.proc = subprocess.Popen(
            ["docker", "exec", "-i", broker.name, "mosquitto_sub", *broker._auth(), "-t", topic_filter, "-t", sync,
             "-F", "%r %t %p"], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, errors="replace")
        self._thread = threading.Thread(target=self._read, daemon=True)
        self._thread.start()
        deadline = time.monotonic() + 15
        while not any(m.topic == sync for m in self.messages):
            assert time.monotonic() < deadline, f"the subscription to {topic_filter} did not come up"
            broker.publish(sync, "1")
            time.sleep(0.25)
        with self._lock:
            self.messages = [m for m in self.messages if m.topic != sync]

    def _read(self) -> None:
        for line in self.proc.stdout:
            flag, _, rest = line.rstrip("\n").partition(" ")
            topic, _, payload = rest.partition(" ")
            with self._lock:
                self.messages.append(Message(time.monotonic(), flag == "1", topic, payload))

    def __enter__(self) -> "Subscriber":
        return self

    def __exit__(self, *exc) -> None:
        self.close()

    def close(self) -> None:
        self.proc.terminate()
        try:
            self.proc.wait(5)
        except subprocess.TimeoutExpired:
            self.proc.kill()

    def mark(self) -> int:
        with self._lock:
            return len(self.messages)

    def since(self, mark: int = 0, topic: str | None = None) -> list[Message]:
        with self._lock:
            return [m for m in self.messages[mark:] if topic is None or m.topic == topic]

    def wait(self, topic: str, payload: str | None = None, mark: int = 0, timeout_s: float = 30, what: str | None = None) -> Message:
        def found():
            return next((m for m in self.since(mark, topic) if payload is None or m.payload == payload), None)

        return wait_until(found, timeout_s=timeout_s, what=what or f"{topic} = {payload!r}", step_s=0.1)


class Feeder:
    """One `mosquitto_pub -l` per topic inside the broker's container; `tick()` writes one integer line to each, so a
    caller drives the rate (and a restarted broker, which ends them, makes `alive()` false)."""

    def __init__(self, broker: Broker, topics: list[str]):
        self.topics = topics
        self.sent = 0
        self.procs = [subprocess.Popen(["docker", "exec", "-i", broker.name, "mosquitto_pub", *broker._auth(), "-t", t, "-l"],
                                       stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                      for t in topics]

    def alive(self) -> bool:
        return all(p.poll() is None for p in self.procs)

    def tick(self) -> None:
        for i, p in enumerate(self.procs):
            try:
                p.stdin.write(f"{1000 + (self.sent + i) % 997}\n".encode())
                p.stdin.flush()
            except (BrokenPipeError, ValueError):
                pass
        self.sent += 1

    def close(self) -> None:
        for p in self.procs:
            try:
                p.stdin.close()
            except OSError:
                pass
            p.terminate()
        for p in self.procs:
            try:
                p.wait(5)
            except subprocess.TimeoutExpired:
                p.kill()


class StubBroker:
    """A broker for one client at a time that does what Mosquitto never does (`m3-mqtt-discovery` 3.2): it refuses the
    subscriptions of `refuse` (0x87 under MQTT 5, 0x80 under 3.1.1), leaves those of `hold` without an answer until
    `answer`, sends the `(topic, payload)` messages of `before_suback[filter]` before it answers that filter, and
    `publish` sends several messages in one write, `retained` as a broker sends those it kept. `options` is the options
    byte of each subscription. It routes nothing. Everything is at QoS 0."""

    def __init__(self, refuse: tuple[str, ...] = (), hold: tuple[str, ...] = (),
                 before_suback: dict[str, list[tuple[str, str]]] | None = None):
        self.refuse, self.hold, self.before_suback = refuse, hold, before_suback or {}
        self.user = self.password = ""
        self.connections = 0
        self.subscriptions: list[str] = []
        self.options: dict[str, int] = {}
        self.messages: list[Message] = []
        self._held: dict[str, bytes] = {}
        self._v5 = False
        self._client: socket.socket | None = None
        self._listener = socket.create_server(("127.0.0.1", 0))
        self.port = self._listener.getsockname()[1]
        threading.Thread(target=self._accept, daemon=True).start()

    def __enter__(self) -> "StubBroker":
        return self

    def __exit__(self, *exc) -> None:
        self._listener.close()
        if self._client:
            self._client.close()

    def _accept(self) -> None:
        while True:
            try:
                self._client, _ = self._listener.accept()
            except OSError:
                return
            with contextlib.suppress(OSError), self._client.makefile("rb") as stream:
                while packet := self._read(stream):
                    self._handle(*packet)

    @staticmethod
    def _read(stream) -> tuple[int, bytes] | None:
        head = stream.read(1)
        if not head:
            return None
        length = shift = 0
        while True:
            (byte,) = stream.read(1)
            length |= (byte & 0x7F) << shift
            shift += 7
            if byte < 0x80:
                return head[0], stream.read(length)

    def _handle(self, head: int, body: bytes) -> None:
        kind = head >> 4
        if kind == 1:  # CONNECT
            self._v5 = body[6] == 5
            self.connections += 1
            self._client.sendall(bytes([0x20, 3, 0, 0, 0] if self._v5 else [0x20, 2, 0, 0]))
        elif kind == 8:  # SUBSCRIBE, of one filter
            topic_filter, _ = self._text(body, 3 + body[2] if self._v5 else 2)
            self.options[topic_filter] = body[-1]
            self.subscriptions.append(topic_filter)
            self.publish(*self.before_suback.get(topic_filter, []))
            if topic_filter in self.hold:
                self._held[topic_filter] = body[:2]
            else:
                self._suback(body[:2], topic_filter not in self.refuse)
        elif kind == 3:  # PUBLISH
            topic, at = self._text(body, 0)
            payload = body[at + 1 + body[at]:] if self._v5 else body[at:]
            self.messages.append(Message(time.monotonic(), bool(head & 1), topic, payload.decode()))
        elif kind == 12:  # PINGREQ
            self._client.sendall(bytes([0xD0, 0]))

    def _suback(self, packet_id: bytes, accept: bool) -> None:
        code = 0 if accept else 0x87 if self._v5 else 0x80
        answer = packet_id + (b"\0" if self._v5 else b"") + bytes([code])
        self._client.sendall(bytes([0x90, len(answer)]) + answer)

    def answer(self, topic_filter: str, accept: bool) -> None:
        """The late answer to a subscription of `hold`."""
        self._suback(self._held.pop(topic_filter), accept)

    @staticmethod
    def _text(body: bytes, at: int) -> tuple[str, int]:
        end = at + 2 + int.from_bytes(body[at:at + 2], "big")
        return body[at + 2:end].decode(), end

    def publish(self, *messages: tuple[str, str], retained: bool = False) -> None:
        packets = b""
        for topic, payload in messages:
            body = len(topic).to_bytes(2, "big") + topic.encode() + (b"\0" if self._v5 else b"") + payload.encode()
            packets += bytes([0x30 | retained, len(body)]) + body
        self._client.sendall(packets)

    def latest(self, topic: str) -> str | None:
        return next((m.payload for m in reversed(self.messages) if m.topic == topic), None)


# --- the unit's settings -------------------------------------------------------------------------------------------

def settings(broker: Broker, **over) -> dict:
    """A whole document of settings (both resources, `split` separates them) that points the unit at `broker`; `over`
    replaces fields. The password
    is always sent (empty for a broker with no auth: the unit of an earlier test may hold one, and a kept password without a
    user is a 422); pass `password=...` to send another."""
    doc = {"enabled": True, "host": GATEWAY, "port": broker.port, "protocol": "5", "client_id": CLIENT_ID,
           "user": broker.user, "password": broker.password, "base_topic": BASE, **TOPICS}
    return {**doc, **over}


def nvs_args(broker: Broker, protocol: str = "5", client_id: str = CLIENT_ID, base: str = BASE,
             topics: dict[str, str] = TOPICS) -> tuple[list[str], dict[str, str]]:
    """`nova-nvs provision` arguments and secrets (`nvs_support.nova_nvs_image`) that store the same settings as
    `settings(broker)` (or the client id, base topic and measurement topics given): the fixture of a unit that
    connects at boot."""
    args = ["--mqtt-host", GATEWAY, "--mqtt-port", str(broker.port), "--mqtt-protocol", protocol,
            "--mqtt-client-id", client_id, "--mqtt-base-topic", base,
            "--mqtt-grid-power-topic", topics["grid_power_topic"],
            "--mqtt-grid-current-l1-topic", topics["grid_current_l1_topic"],
            "--mqtt-grid-current-l2-topic", topics["grid_current_l2_topic"],
            "--mqtt-grid-current-l3-topic", topics["grid_current_l3_topic"],
            "--mqtt-grid-voltage-topic", topics["grid_voltage_topic"]]
    secrets = {}
    if broker.auth:
        args += ["--mqtt-user", broker.user]
        secrets["mqtt_password"] = broker.password
    return args, secrets


def split(doc: dict) -> tuple[dict, dict]:
    """`(connection, measurements)`: the two PUT bodies of a `settings` document."""
    return ({k: v for k, v in doc.items() if k not in MEASUREMENT_FIELDS},
            {k: v for k, v in doc.items() if k in MEASUREMENT_FIELDS})


def put_resource(unit, path: str, body: dict, timeout_s: float = 120) -> dict:
    """One PUT, retried while the image is not yet marked valid (409 `image_not_confirmed`, about 31 s after a start).
    Returns the 200's document."""
    deadline = time.monotonic() + timeout_s
    while True:
        status, answer = api(unit, "PUT", path, body, session=True, timeout=30)
        if status == 409 and answer["error"]["code"] == "image_not_confirmed" and time.monotonic() < deadline:
            time.sleep(2)
            continue
        assert status == 200, (path, status, answer)
        return answer


def put(unit, doc: dict, timeout_s: float = 120) -> dict:
    """Store a `settings` document through the two resources. Each stored PUT clears the readings and starts a new
    session, so only the parts that change are sent (the connection when neither does: a PUT always means a new
    session here), and the session a caller then waits for is the one of the LAST PUT:
    - the measurements alone when the connection is the stored one;
    - both: the measurements first, then the connection. When the stored broker is the one of `doc`, the client is
      switched off in between, so that no session of the first PUT can be taken for the last one.

    Returns both documents merged, the answer of each PUT sent and a read of the other resource: the connection's
    fields, `password_set`, `status`, the topics, `use_retained`, `mqtt_state` and `readings`. The connection is
    never read between the measurements PUT and this function's return when only the measurements are sent, so
    `readings` is the PUT's own answer."""
    connection, topics = split(doc)
    topics.setdefault("use_retained", False)  # absent is `false` on the wire too
    stored, stored_topics = get(unit), measurements(unit)
    moved = any(stored_topics[k] != v for k, v in topics.items())
    password = connection.get("password")
    changed = (any(stored[k] != v for k, v in connection.items() if k != "password")
               or bool(password) or (password == "" and stored["password_set"]))
    answered = answered_topics = None
    if moved:
        same_broker = stored["enabled"] and (stored["host"], stored["port"]) == (connection["host"], connection["port"])
        if changed and same_broker:
            put_resource(unit, MQTT, {**connection, "enabled": False}, timeout_s)
        answered_topics = put_resource(unit, MEASUREMENTS, topics, timeout_s)
    if changed or not moved:
        answered = put_resource(unit, MQTT, connection, timeout_s)
    return {**(answered or get(unit)), **(answered_topics or measurements(unit))}


def get(unit) -> dict:
    """`GET installer/mqtt`: the connection and the status. The heap tests poll it: no other request here."""
    status, doc = api(unit, "GET", MQTT, session=True, timeout=20)
    assert status == 200, (status, doc)
    return doc


def measurements(unit) -> dict:
    """`GET installer/measurements`: the topics, `use_retained`, `mqtt_state` and the readings."""
    status, doc = api(unit, "GET", MEASUREMENTS, session=True, timeout=20)
    assert status == 200, (status, doc)
    return doc


def readings_of(unit) -> dict:
    return measurements(unit)["readings"]


def status_of(unit) -> dict:
    return get(unit)["status"]


def wait_state(unit, state: str, timeout_s: float, step_s: float = 0.5) -> dict:
    """Wait for the connection state; returns the status document.

    Right after a `PUT installer/mqtt` on a connected unit the status can still show the OLD session's `connected`, and
    a message published then reaches the broker before Nova's new SUBSCRIBE and is lost. After such a PUT: wait for the
    new session's `online` at an observer (a live one, not the retained copy), then `wait_state(connected)`, then
    publish (`test_mqtt_yield.py::test_scenario_low_heap`)."""
    last: list = [None]

    def ready():
        st = status_of(unit)
        last[0] = (st["state"], st["last_error"])
        return st if st["state"] == state else None

    try:
        return wait_until(ready, timeout_s=timeout_s, what=f"MQTT state {state}", step_s=step_s)
    except AssertionError as e:
        raise AssertionError(f"{e}; last state and error seen: {last[0]}") from None


def wait_reading(unit, key: str, pred, timeout_s: float = 15, what: str | None = None) -> dict:
    """Wait until `readings[key]` satisfies `pred(reading_or_None)`; returns the reading."""
    def ready():
        r = readings_of(unit)[key]
        return (r or "empty") if pred(r) else None

    got = wait_until(ready, timeout_s=timeout_s, what=what or f"reading {key}", step_s=0.3)
    return None if got == "empty" else got


def states_in_log(text: str) -> list[tuple[int, str]]:
    """Every `mqtt: <state>` line of the unit's console, with its device milliseconds."""
    return [(int(m.group(1)), m.group(2)) for m in STATE_LINE.finditer(text)]


def hold_in_reset_until_will(unit, sub: Subscriber, availability: str = f"{BASE}/availability", bound_s: float = 60) -> float:
    """A chip reset with no way back yet: `en low` holds the chip, so the session is cut without a FIN or a DISCONNECT,
    and the broker must publish the will `offline`. Returns the seconds from the reset to the will at `sub`, which
    watches `availability`. The chip stays in reset: the caller releases it with `release_reset`."""
    from test_smoke_chain import _control
    mark = sub.mark()
    t0 = time.monotonic()
    assert _control(unit["emu_ctl"], "en low") == "ok", "esp-emu refused `en low`"
    sub.wait(availability, "offline", mark=mark, timeout_s=bound_s + 10, what="the last will `offline`")
    return time.monotonic() - t0


def release_reset(unit) -> None:
    from test_smoke_chain import _control
    assert _control(unit["emu_ctl"], "en high") == "ok", "esp-emu refused `en high`"


def main_stack_high_water(log: Path, after_ms: int | None = None, timeout_s: float = 30) -> int:
    """The highest main-stack high-water mark of the console `log` (every boot in it), once a sample later than
    `after_ms` (guest ms of the last boot, None: any) is there: the mark is a running maximum, so that sample covers
    everything before it."""
    def ready():
        samples = [(int(t), int(hw)) for t, hw in STACK_LINE.findall(log.read_text(errors="replace"))]
        return samples if samples and (after_ms is None or samples[-1][0] > after_ms) else None

    samples = wait_until(ready, timeout_s=timeout_s, what="a main stack sample", step_s=1)
    return max(hw for _, hw in samples)
