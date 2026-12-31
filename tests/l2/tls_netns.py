"""The two TLS cases that need a real network stack between the unit and the server (test_tls_client.py, change
`m6-tls-client` task 3.1). Run inside a new user and network namespace, where this process is root of its own empty
network and nothing of the host's is touched:

    unshare -Urn python tls_netns.py <flash image> <work directory> <result.json>

It makes a `tap` (10.0.2.1) with a DHCP and an SNTP server on it, runs esp-emu on it, and forwards a port of its
loopback to the unit, so that the helpers of the suite work unchanged. Then:
- stall: `nft` drops every segment that the server of port 8443 sends after its SYN-ACK, so it never acknowledges;
- lost: the link of the tap goes down while the handshake waits for the server, and comes back after 20 s.
"""
import json
import os
import re
import socket
import subprocess
import sys
import threading
import time
from pathlib import Path

from console_support import api, emu_log, stats
from rfid_support import BADGE_A, KNOWN_LINE, present
from sntp_server import build_reply
from test_flash_churn import stored_after
from test_http import STATION, _info_ok, wait_until
from tls_support import GATEWAY, Server, boots, connect, fixture, silent, tls_server

STALL_PORT, LOST_PORT = 8443, 8444
ENDED = re.compile(r"^\s*(\d+) WARN\s+nova_esp32::tls: tls: tls\.test: handshake: timeout ", re.M)


def _run(*command: str) -> None:
    subprocess.run(command, check=True, capture_output=True, timeout=30)


def _udp(address: str, port: int, answer, *, device: bytes | None = None) -> None:
    sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_BROADCAST, 1)
    if device:
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_BINDTODEVICE, device)
    sock.bind((address, port))

    def serve():
        while True:
            try:
                request, peer = sock.recvfrom(1500)
                reply, to = answer(request, peer)
                if reply:
                    sock.sendto(reply, to)
            except OSError:  # the link is down
                time.sleep(0.1)

    threading.Thread(target=serve, daemon=True).start()


def _dhcp(request: bytes, peer):
    """One lease, 10.0.2.2: OFFER to a DISCOVER, ACK to a REQUEST."""
    if len(request) < 244 or request[0] != 1:
        return None, None
    at, kind = 240, None
    while at < len(request) and request[at] != 255:
        if request[at] == 0:
            at += 1
            continue
        if request[at] == 53:
            kind = request[at + 2]
        at += 2 + request[at + 1]
    if kind not in (1, 3):
        return None, None
    server = socket.inet_aton(GATEWAY)
    reply = bytearray(240)
    reply[0:4] = b"\x02\x01\x06\x00"
    reply[4:8], reply[10:12], reply[28:44] = request[4:8], request[10:12], request[28:44]
    reply[16:20], reply[20:24] = socket.inet_aton(STATION), server
    reply[236:240] = request[236:240]
    reply += bytes([53, 1, 2 if kind == 1 else 5, 54, 4]) + server + bytes([51, 4]) + (86400).to_bytes(4, "big")
    reply += bytes([1, 4, 255, 255, 255, 0, 3, 4]) + server + bytes([6, 4]) + server + b"\xff"
    return bytes(reply), ("255.255.255.255", 68)


def _forward(sock, seen) -> None:
    """The host's loopback to the unit's port 80."""
    with socket.create_connection((STATION, 80), timeout=30) as unit:
        sock.settimeout(120)
        unit.settimeout(120)

        def pipe(source, sink):
            try:
                while chunk := source.recv(4096):
                    sink.sendall(chunk)
                sink.shutdown(socket.SHUT_WR)
            except OSError:
                pass

        back = threading.Thread(target=pipe, args=(unit, sock), daemon=True)
        back.start()
        pipe(sock, unit)
        back.join(timeout=120)


class _Call:
    """One connection of the unit, in a thread; returns once its server has the first bytes."""

    def __init__(self, unit, server: Server):
        self.result: dict = {}
        known = len(server.connections)
        self.thread = threading.Thread(target=self._run, args=(unit, server.port), daemon=True)
        self.thread.start()
        wait_until(lambda: len(server.connections) > known and server.connections[-1]["data"], timeout_s=30,
                   what="the ClientHello at the server", step_s=0.02)

    def _run(self, unit, port):
        try:
            self.result = connect(unit, port, address=GATEWAY)
        except Exception as e:  # noqa: BLE001 - reported in the figures
            self.result = {"error": repr(e)}

    def answer(self) -> dict:
        self.thread.join(timeout=120)
        return self.result


def _stall(unit, server: Server) -> dict:
    present(unit, "c0ffee11")  # an unknown badge: the reader is known to work
    call = _Call(unit, server)
    began = time.monotonic()
    before = stats(unit)["uptime_ms"]
    mark = len(emu_log(unit))
    status, doc = api(unit, "POST", "/api/v1/commands/mode", {"mode": "off"})
    assert status == 200, (status, doc)
    wait_until(lambda: "config: UserStored" in emu_log(unit)[mark:], timeout_s=10, what="the Off stored", step_s=0.05)
    stored_waiting = call.thread.is_alive()
    stored = stored_after(emu_log(unit)[mark:], before)
    seen = emu_log(unit).count(KNOWN_LINE)
    try:
        present(unit, BADGE_A, KNOWN_LINE)
    except AssertionError:
        pass  # reported below
    badge = emu_log(unit).count(KNOWN_LINE) > seen
    read_waiting = badge and call.thread.is_alive()
    return {"off_stored_ms": None if stored is None else stored - before, "off_stored_while_waiting": stored_waiting,
            "badge_read": badge, "badge_read_while_waiting": read_waiting,
            "badge_read_host_s": round(time.monotonic() - began, 1), "answer": call.answer()}


def _lost(unit, server: Server, good: Server) -> dict:
    """The answer of the route is lost with the network (the HTTP server gives up on its write): the console says how
    the handshake ended, and the next connection that its memory is free."""
    time.sleep(2)
    before = stats(unit)
    mark = len(emu_log(unit))
    call = _Call(unit, server)
    time.sleep(1)
    _run("ip", "link", "set", "tap0", "down")
    try:
        time.sleep(20)
    finally:
        _run("ip", "link", "set", "tap0", "up")
    call.answer()
    ended = [int(m.group(1)) for m in ENDED.finditer(emu_log(unit)[mark:])]
    wait_until(lambda: _info_ok(unit["port"], STATION), timeout_s=60, what="HTTP after the link came back")
    time.sleep(2)
    return {"ended_ms_after_the_request": ended[0] - before["uptime_ms"] if ended else None,
            "heap_free_before": before["heap"]["free"], "heap_free_after": stats(unit)["heap"]["free"],
            "next": connect(unit, good.port)}


def main(flash: str, workdir: str, out: str) -> None:
    work = Path(workdir)
    _run("ip", "link", "set", "lo", "up")
    _run("ip", "tuntap", "add", "tap0", "mode", "tap")
    _run("ip", "addr", "add", f"{GATEWAY}/24", "dev", "tap0")
    _run("ip", "link", "set", "tap0", "up")
    nft = "/usr/sbin/nft" if Path("/usr/sbin/nft").exists() else "nft"
    _run(nft, "add table inet t; add chain inet t out { type filter hook output priority 0 ; }; "
              f"add rule inet t out tcp sport {STALL_PORT} tcp flags & syn == 0 counter drop")
    _udp("", 67, _dhcp, device=b"tap0")
    _udp(GATEWAY, int(os.environ.get("NOVA_L2_SNTP_PORT", "12123")),
         lambda request, peer: (build_reply(request, "good"), peer))
    forward = Server(_forward)
    servers = {port: Server(silent, GATEWAY, port) for port in (STALL_PORT, LOST_PORT)}
    log = work / "emu.log"
    with log.open("wb") as console:
        emu = subprocess.Popen(["esp-emu", "--chip", "esp32s3", "--firmware", flash, "--net",
                                "tap,ifname=tap0,net=10.0.2.0/24", "--timeout", "900s"], stdout=console,
                               stderr=subprocess.STDOUT, env={**os.environ, "ESP_EMU_DISABLE_AUTOUPDATES": "1"})
    unit = {"port": forward.port, "emu_log": log, "auth": {}}
    try:
        wait_until(lambda: _info_ok(forward.port, STATION), timeout_s=120, what="HTTP through the tap")
        with tls_server(*fixture("server-rsa"), address=GATEWAY) as good:
            wait_until(lambda: connect(unit, good.port)["error"] is None, timeout_s=200, step_s=3,
                       what="the clock set and a connection open")
            wait_until(lambda: stats(unit)["uptime_ms"] > 35_000, timeout_s=200, what="the image marked valid")
            result = {"stall": _stall(unit, servers[STALL_PORT]), "lost": _lost(unit, servers[LOST_PORT], good)}
    finally:
        emu.kill()
        emu.wait()
    result["restarted"] = boots(log.read_text(errors="replace")) != 1
    Path(out).write_text(json.dumps(result))


if __name__ == "__main__":
    main(*sys.argv[1:4])
