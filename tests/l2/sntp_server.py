"""A small SNTP responder for the L2 tests (change m1-firmware-integration task 4.4, m1-config task 6.4).

It listens on the host's loopback; esp-emu's user-mode network redirects traffic to its gateway address
(10.0.2.1 with `net=10.0.2.0/24`) to 127.0.0.1 on the host (docs/guides/NETWORKING.md), so the firmware reaches it
with the stored SNTP server `10.0.2.1`. Port 123 is privileged, so the test images use the port of
`NOVA_SNTP_PORT` (see firmware/esp32/src/sntp.rs).

Each request is answered according to the behaviour scripted for it (the last behaviour repeats):

    good         a correct reply carrying the host's clock
    wrong_nonce  originate timestamp that is not the client's nonce (a spoofed or stale reply)
    kod          stratum 0 with leap indicator 3 ("RATE" kiss-o'-death, as ntpd and chrony send it)
    li3          stratum 2 with leap indicator 3 (an unsynchronised server)
    old_time     a correct reply, but a transmit time of 2020-01-01 (before any firmware build)
    silent       no reply at all

L2 evidence only: it models a server, it is not one.
"""
import socket
import struct
import threading
import time

NTP_TO_UNIX_S = 2_208_988_800
BEHAVIOURS = ("good", "wrong_nonce", "kod", "li3", "old_time", "silent")
ROUND_2020_UNIX_S = 1_577_836_800


def ntp_timestamp(unix_s: float) -> bytes:
    secs = int(unix_s) + NTP_TO_UNIX_S
    frac = int((unix_s - int(unix_s)) * (1 << 32))
    return struct.pack(">II", secs & 0xFFFFFFFF, frac)


def build_reply(request: bytes, behaviour: str, now: float | None = None) -> bytes | None:
    """The 48-byte reply for `behaviour`, or None for silence."""
    if behaviour == "silent":
        return None
    now = time.time() if now is None else now
    nonce = request[40:48]
    leap, stratum, originate = 0, 2, nonce
    transmit = ntp_timestamp(now)
    if behaviour == "wrong_nonce":
        originate = bytes(b ^ 0xFF for b in nonce)
    elif behaviour == "kod":
        leap, stratum = 3, 0
    elif behaviour == "li3":
        leap = 3
    elif behaviour == "old_time":
        transmit = ntp_timestamp(ROUND_2020_UNIX_S)
    elif behaviour != "good":
        raise ValueError(f"unknown behaviour {behaviour!r}")
    first = (leap << 6) | (4 << 3) | 4  # version 4, mode 4 (server)
    reply = bytearray(48)
    reply[0], reply[1] = first, stratum
    reply[2] = 6  # poll
    reply[3] = 0xEC  # precision
    reply[12:16] = b"L2SV" if stratum else b"RATE"
    reply[16:24] = ntp_timestamp(now)  # reference
    reply[24:32] = originate
    reply[32:40] = ntp_timestamp(now)  # receive
    reply[40:48] = transmit
    return bytes(reply)


class SntpServer:
    """UDP server thread. `requests` holds (host monotonic s, client nonce, behaviour) per request."""

    def __init__(self, port: int, behaviours: list[str]):
        assert behaviours and all(b in BEHAVIOURS for b in behaviours), behaviours
        self.port = port
        self.behaviours = behaviours
        self.requests: list[tuple[float, bytes, str]] = []
        self._lock = threading.Lock()
        self._stop = threading.Event()
        self._sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self._sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            self._sock.bind(("127.0.0.1", port))
        except OSError as e:
            raise RuntimeError(f"cannot bind the SNTP test server on 127.0.0.1:{port}: {e}") from e
        self._sock.settimeout(0.2)
        self._thread = threading.Thread(target=self._run, daemon=True)

    def __enter__(self) -> "SntpServer":
        self._thread.start()
        return self

    def __exit__(self, *exc) -> None:
        self._stop.set()
        self._thread.join(timeout=5)
        self._sock.close()

    def snapshot(self) -> list[tuple[float, bytes, str]]:
        with self._lock:
            return list(self.requests)

    def _run(self) -> None:
        while not self._stop.is_set():
            try:
                data, peer = self._sock.recvfrom(2048)
            except socket.timeout:
                continue
            except OSError:
                return
            if len(data) < 48 or data[0] & 7 != 3:
                continue  # not a client request
            with self._lock:
                n = len(self.requests)
                behaviour = self.behaviours[min(n, len(self.behaviours) - 1)]
                self.requests.append((time.monotonic(), data[40:48], behaviour))
            reply = build_reply(data, behaviour)
            if reply is not None:
                self._sock.sendto(reply, peer)
