"""Core relay: connects as a TCP client to both ends and bridges RAPI lines."""
from __future__ import annotations

import asyncio
import json
import re
import time
from collections.abc import Callable

from .augment import (CABLE_RATINGS, DISPLAY, HOT_LEVELS, INTERCEPTED, L2_MAX_AMPS, MIN_AMPS, REWRITTEN, SIM_MAX_AMPS,
                      ControllerState)

ESP_TO_EVSE = "ESP→EVSE"
EVSE_TO_ESP = "EVSE→ESP"
ASYNC_PREFIXES = (b"$AT", b"$AB", b"$AN", b"$WF")
MAX_CMD_LEN = 31
SEQ_RE = re.compile(rb"^:[0-9A-Fa-f]{2}$")
RECONNECT_S = 0.25
# Seconds from a `$FR` to its `$AB` (--augment). The controller source puts the `$AB` about 4.5-9 s after a `$FR`
# (m1-debug-console task 1.2); the simulator emits none, so the relay stands in. Unmeasured on a real controller (L3).
FR_BOOT_DELAY_S = 5.0
# An overheated controller listens once in this long; its serial buffer holds this many bytes meanwhile.
DEAF_S = 5.0
RX_BUFFER = 63
# Control commands that set the emulated controller up (--augment).
SETUP_COMMANDS = ("fr-real", "fr-delay", "menu", "cable", "selftest", "ground", "stuck-relay", "overheat", "pp-build", "sa-build", "fc-build",
                  "rgb-build", "lcd-build", "version", "level", "maximum", "hwmax", "ammeter", "faults")


def checksum(data: bytes, marker: bytes = b"^") -> int:
    """XOR (marker ^) or additive (marker *) checksum of the bytes before the marker."""
    if marker == b"*":
        return sum(data) & 0xFF
    x = 0
    for b in data:
        x ^= b
    return x


def with_checksum(body: bytes) -> bytes:
    return body + b"^%02X" % checksum(body)


def split_checksum(line: bytes) -> tuple[bytes, bytes, bytes | None]:
    """Return (body, marker, checksum_text); checksum_text is None when absent."""
    i = max(line.rfind(b"^"), line.rfind(b"*"))
    if i < 0:
        return line, b"^", None
    return line[:i], line[i : i + 1], line[i + 1 :]


def checksum_valid(line: bytes) -> bool:
    body, marker, chk = split_checksum(line)
    return chk is not None and chk.upper() == b"%02X" % checksum(body, marker)


def escape(data: bytes) -> str:
    out = []
    for b in data:
        if b == 0x5C:
            out.append("\\\\")
        elif b == 13:
            out.append("\\r")
        elif b == 10:
            out.append("\\n")
        elif 32 <= b < 127:
            out.append(chr(b))
        else:
            out.append("\\x%02x" % b)
    return "".join(out)


class LineFramer:
    """Splits a byte stream into (line, terminator) on CR / LF / CRLF."""

    def __init__(self) -> None:
        self.buf = bytearray()

    def feed(self, data: bytes) -> list[tuple[bytes, bytes]]:
        self.buf += data
        out = []
        while True:
            idx = next((i for i, b in enumerate(self.buf) if b in (10, 13)), -1)
            if idx < 0:
                if len(self.buf) > 65536:  # runaway garbage without terminator
                    out.append((bytes(self.buf), b""))
                    self.buf.clear()
                break
            term = bytes(self.buf[idx : idx + 1])
            if term == b"\r" and idx + 1 < len(self.buf) and self.buf[idx + 1] == 10:
                term = b"\r\n"
            out.append((bytes(self.buf[:idx]), term))
            del self.buf[: idx + len(term)]
        return out


class Side:
    def __init__(self, name: str, host: str, port: int) -> None:
        self.name, self.host, self.port = name, host, port
        self.writer: asyncio.StreamWriter | None = None

    @property
    def connected(self) -> bool:
        return self.writer is not None


class Relay:
    def __init__(self, esp: tuple[str, int], evse: tuple[str, int],
                 control: tuple[str, int] = ("127.0.0.1", 0),
                 log_path: str | None = None, strict: bool = False, augment: bool = False,
                 clock: Callable[[], float] = time.monotonic, tick_s: float = 0.05,
                 fr_boot_delay_s: float | None = FR_BOOT_DELAY_S, button: bool = True, deaf_s: float = DEAF_S) -> None:
        if augment and not strict:
            raise ValueError("augment needs strict framing")
        if not button and not augment:
            raise ValueError("a controller without a button needs augment")
        if control[0] not in ("127.0.0.1", "localhost"):
            raise ValueError("control interface may only bind 127.0.0.1")
        self.control_host = "127.0.0.1"
        self.control_port = control[1]
        self.esp = Side("esp", *esp)
        self.evse = Side("evse", *evse)
        self.strict = strict
        self.ctl = ControllerState(clock, button=button) if augment else None
        self.tick_s = tick_s
        # Augment only: seconds from a `$FR` to the `$AB` of the reboot it causes (None: the simulator's silence).
        self.fr_boot_delay_s = fr_boot_delay_s
        # `$FR` as on a controller (no reply, deaf until the `$AB`) rather than as the simulator answers it.
        self.fr_real = False
        self.lose_fr = False
        self.booting = False
        self.deaf_s = deaf_s
        self.held: list[tuple[bytes, bytes]] = []  # ESP lines waiting in a deaf controller's buffer
        self.listen_at = 0.0
        # FIFO of in-flight commands toward the simulator: command name (from the ESP) or b'int' (ours)
        self.inflight: list[bytes] = []
        self.at_due = False  # a hot controller's current changed by a `$SC`: `$AT` after its reply
        self.drop_n = 0
        self.drop_write = False  # lose the reply of the next installer write (augment)
        self.delay_ms = 0
        self.corrupt_next = False
        self.cut_until = 0.0
        self.pending_seq: list[bytes] = []
        self.log_lines: list[str] = []
        self._log_file = open(log_path, "a", encoding="utf-8", buffering=1) if log_path else None
        self._t0 = time.monotonic()
        self._tasks: list[asyncio.Task] = []
        self._server: asyncio.AbstractServer | None = None

    # ---- logging -------------------------------------------------------
    def now_ms(self) -> int:
        return int((time.monotonic() - self._t0) * 1000)

    def _emit(self, text: str) -> None:
        line = f"{self.now_ms():>8} {text}"
        self.log_lines.append(line)
        if self._log_file:
            self._log_file.write(line + "\n")

    def log_frame(self, direction: str, marker: str, data: bytes) -> None:
        self._emit(f"{direction} {marker} {escape(data)}")

    def log_event(self, text: str) -> None:
        self._emit(f"EVENT {text}")

    # ---- lifecycle -----------------------------------------------------
    async def start(self) -> None:
        self._server = await asyncio.start_server(self._control_client, self.control_host, self.control_port)
        self.control_port = self._server.sockets[0].getsockname()[1]
        for side, handler in ((self.esp, self._on_esp_line), (self.evse, self._on_evse_line)):
            self._tasks.append(asyncio.create_task(self._connect_loop(side, handler)))
        if self.ctl:
            self._tasks.append(asyncio.create_task(self._tick_loop()))

    async def stop(self) -> None:
        for t in self._tasks:
            t.cancel()
        await asyncio.gather(*self._tasks, return_exceptions=True)
        for side in (self.esp, self.evse):
            if side.writer:
                side.writer.close()
        if self._server:
            self._server.close()
            await self._server.wait_closed()
        if self._log_file:
            self._log_file.close()

    async def _connect_loop(self, side: Side, handler) -> None:
        was_connected = False
        while True:
            try:
                reader, writer = await asyncio.open_connection(side.host, side.port)
            except OSError:
                await asyncio.sleep(RECONNECT_S)
                continue
            side.writer = writer
            self.log_event(f"{side.name} {'reconnected' if was_connected else 'connected'}")
            was_connected = True
            framer = LineFramer()
            try:
                while data := await reader.read(4096):
                    for line, term in framer.feed(data):
                        await handler(line, term)
            except (OSError, asyncio.IncompleteReadError):
                pass
            side.writer = None
            writer.close()
            self.pending_seq.clear()
            self.inflight.clear()
            self.held.clear()
            self.log_event(f"{side.name} disconnected")
            await asyncio.sleep(RECONNECT_S)

    # ---- output --------------------------------------------------------
    @property
    def cut_active(self) -> bool:
        return time.monotonic() < self.cut_until

    async def _send(self, side: Side, direction: str, data: bytes, marker: str) -> None:
        if self.cut_active or side.writer is None:
            self.log_frame(direction, "dropped", data)
            return
        try:
            side.writer.write(data)
            await side.writer.drain()
        except OSError:
            self.log_frame(direction, "dropped", data)
            return
        self.log_frame(direction, marker, data)

    # ---- augmentation ----------------------------------------------------
    @property
    def augment_active(self) -> bool:
        return self.ctl is not None and self.strict

    async def _tick_loop(self) -> None:
        while True:
            await asyncio.sleep(self.tick_s)
            await self.tick()

    async def tick(self) -> None:
        """Heartbeat expiry check; forwards `$SC <hb> V` to the simulator so its state follows."""
        if not self.augment_active:
            return
        if self.held and not self.booting and (not self.ctl.deaf_between_listens
                                               or time.monotonic() >= self.listen_at):
            await self._listen()
        if self.booting:
            return
        if self.ctl.look():
            self.log_event("stuck relay found")
            await self._send_at()
        expired, amps = self.ctl.tick()
        if expired:
            self.log_event(f"heartbeat expired: fallback={self.ctl.hb_current} A, trigger=2")
        if amps is not None:
            await self._send_internal_sc(amps)
            if self.ctl.hot:
                await self._send_at()

    async def _send_at(self) -> None:
        await self._send(self.esp, EVSE_TO_ESP, with_checksum(self.ctl.at_body()) + b"\r", "injected")

    async def _send_internal_sc(self, amps: int) -> None:
        await self._send_internal(b"$SC %d V" % min(amps, SIM_MAX_AMPS))

    async def _send_internal(self, body: bytes) -> None:
        """Our own command to the simulator; works during a link cut (the cut is on the UART)."""
        w = self.evse.writer
        data = with_checksum(body) + b"\r"
        if w is None:
            self.log_frame(ESP_TO_EVSE, "dropped", data)
            return
        self.inflight.append(b"int")
        try:
            w.write(data)
            await w.drain()
        except OSError:
            self.inflight.pop()
            self.log_frame(ESP_TO_EVSE, "dropped", data)
            return
        self.log_frame(ESP_TO_EVSE, "injected", data)

    async def _send_boot(self) -> None:
        """The `$AB` of a start, then the `$AT` of a start that shows a fault."""
        await self._send(self.esp, EVSE_TO_ESP, with_checksum(self.ctl.ab_body()) + b"\r", "injected")
        if self.ctl.loop_state is not None:
            await self._send_at()

    async def _fr_boot(self, delay_s: float) -> None:
        """The controller's reboot after a `$FR`: volatile state lost, then `Init()`'s forced `$AT 00` (boot state,
        boot lock flag) and the `$AB` boot line, in the order of the controller source."""
        await asyncio.sleep(delay_s)
        self.ctl.reboot(lock=None)
        self.log_event(f"simulated controller reboot after $FR ({delay_s:g}s)")
        await self._send_boot_state()
        await self._send_boot()

    def _hold(self, line: bytes, term: bytes) -> None:
        if not self.held:
            self.listen_at = time.monotonic() + self.deaf_s
        if sum(len(x) + 1 for x, _ in self.held) + len(line) + 1 > RX_BUFFER:
            self.log_frame(ESP_TO_EVSE, "dropped", line + term)
            return
        self.held.append((line, term))

    async def _listen(self) -> None:
        held, self.held = self.held, []
        for line, term in held:
            if self.booting:  # one of them was a `$FR`
                self._hold(line, term)
            else:
                await self._hear(line, term)

    async def _real_fr(self, delay_s: float) -> None:
        """A controller's `$FR`: it resets without a reply, says `$AT 00`, then nothing until the `$AB`."""
        await self._send_internal(b"$FR")
        self.ctl.reboot(lock=None)
        await self._send_boot_state()
        await asyncio.sleep(delay_s)
        self.ctl.last_pulse = self.ctl.clock()
        self.log_event(f"simulated controller reboot after $FR ({delay_s:g}s)")
        await self._send_boot()
        self.booting = False
        await self._listen()

    async def _send_boot_state(self) -> None:
        """`Init()`'s forced `$AT 00`, before the start's checks."""
        at = b"$AT 00 00 16 %s" % (b"4000" if self.ctl.lock_flag else b"0000")
        await self._send(self.esp, EVSE_TO_ESP, with_checksum(at) + b"\r", "injected")

    async def _augment_esp(self, body: bytes, seq: bytes | None, with_chk: bool, raw: bytes) -> bool:
        """Answer an augmented command. True when handled (not forwarded)."""
        name = body.split(b" ", 1)[0].upper()
        if name == b"$FR" and self.lose_fr:
            self.lose_fr = False
            self.log_frame(ESP_TO_EVSE, "dropped", raw)
            return True
        if name == b"$FR" and self.fr_real and self.fr_boot_delay_s is not None:
            self.log_frame(ESP_TO_EVSE, "answered", raw)
            self.booting = True
            self._tasks.append(asyncio.create_task(self._real_fr(self.fr_boot_delay_s)))
            return True
        if name == b"$FR" and self.fr_boot_delay_s is not None:
            # The simulator answers `$OK` and never reboots (no `$AB`): the real controller does, and the link's
            # reboot handling is what a console `$FR` is for. The `$FR` itself is still forwarded.
            self._tasks.append(asyncio.create_task(self._fr_boot(self.fr_boot_delay_s)))
        if name in (b"$FS", b"$FE"):
            self.ctl.run_command(name)
            return False
        if name == b"$SC":
            before = self.ctl.applied
            reply, write = self._observe_sc(body)
            if reply is None:
                return False
            await self._answer(reply, seq, with_chk, raw, write)
            if self.ctl.applied != before:
                await self._send_internal_sc(self.ctl.applied)
            return True
        if name in DISPLAY:
            reply, sequenced = self.ctl.display(body, seq is not None)
            await self._answer(reply, seq if sequenced else None, with_chk or seq is not None, raw)
            return True
        if name not in INTERCEPTED:
            return False
        if name == b"$SY" and body.split()[1:] == [b"165"]:
            self.log_event("WARNING: $SY 165 (heartbeat ack) received: the Nova link must never send it")
        result = self.ctl.handle(body)
        if result is None:
            return False
        reply, sc = result
        await self._answer(reply, seq, with_chk, raw, name in (b"$FF", b"$SL", b"$SA", b"$S0", b"$FC"))
        if sc is not None:
            await self._send_internal_sc(sc)
        if self.ctl.loop_ended:
            self.ctl.loop_ended = False
            await self._send_internal(b"$FE")
        return True

    def _observe_sc(self, body: bytes) -> tuple[bytes | None, bool]:
        """Note the current of a `$SC n [V|M]`. Returns the relay's reply (None to forward it) and whether it is an
        installer write (no `V`)."""
        tokens = body.split()
        mode = tokens[2].upper() if len(tokens) == 3 else None
        if len(tokens) not in (2, 3) or not tokens[1].isdigit() or mode not in (None, b"V", b"M"):
            return None, False
        before = self.ctl.applied
        reply = self.ctl.sc(int(tokens[1]), mode)
        self.at_due = reply is None and bool(self.ctl.hot) and self.ctl.applied != before
        return reply, mode != b"V"

    async def _answer(self, reply: bytes, seq: bytes | None, with_chk: bool, raw: bytes, write: bool = False) -> None:
        """The relay's own reply to an ESP command: the command is logged `answered` before it, so the frame log
        keeps the ESP's commands in wire order."""
        self.log_frame(ESP_TO_EVSE, "answered", raw)
        if seq:
            reply += b" " + seq
        if with_chk or seq:
            reply = with_checksum(reply)
        if write and self.drop_write:
            self.drop_write = False
            self.log_frame(EVSE_TO_ESP, "dropped", reply + b"\r")
            return
        await self._send(self.esp, EVSE_TO_ESP, reply + b"\r", "injected")

    # ---- ESP -> EVSE ---------------------------------------------------
    async def _on_esp_line(self, line: bytes, term: bytes) -> None:
        raw = line + term
        if self.cut_active:
            self.log_frame(ESP_TO_EVSE, "dropped", raw)
            return
        if self.augment_active and (self.booting or self.ctl.deaf_between_listens):
            self._hold(line, term)
            return
        await self._hear(line, term)

    async def _hear(self, line: bytes, term: bytes) -> None:
        """A line the controller reads."""
        raw = line + term
        if not self.strict:
            await self._send(self.evse, ESP_TO_EVSE, raw, "forwarded")
            return
        if not line:
            self.log_frame(ESP_TO_EVSE, "dropped", raw)
            return
        if len(line) > MAX_CMD_LEN:  # AVR silently drops over-long lines
            self.log_frame(ESP_TO_EVSE, "dropped", raw)
            return
        body, marker, chk = split_checksum(line)
        valid = chk is not None and chk.upper() == b"%02X" % checksum(body, marker)
        tokens = body.split(b" ")
        seq = None
        if len(tokens) > 1 and SEQ_RE.match(tokens[-1]):
            seq = tokens[-1]
            body = b" ".join(tokens[:-1])
        if chk is not None and not valid:
            # Real controller (rapi_proc.cpp tokenize failure): resets the seq id and
            # answers `$NK^21` without it. Answer here; the simulator never sees it.
            self.log_frame(ESP_TO_EVSE, "dropped", raw)
            await self._send(self.esp, EVSE_TO_ESP, with_checksum(b"$NK") + b"\r", "injected")
            return
        if self.augment_active and body.startswith(b"$") and await self._augment_esp(body, seq, chk is not None, raw):
            return
        out = body if chk is None else with_checksum(body)
        if body.startswith(b"$"):
            self.pending_seq.append(seq or b"")
            del self.pending_seq[:-64]
            if self.augment_active:
                self.inflight.append(body.split(b" ", 1)[0].upper())
                del self.inflight[:-64]
        await self._send(self.evse, ESP_TO_EVSE, out + b"\r", "forwarded")

    # ---- EVSE -> ESP ---------------------------------------------------
    async def _on_evse_line(self, line: bytes, term: bytes) -> None:
        raw = line + term
        is_response = line.startswith((b"$OK", b"$NK"))
        kind = b""
        if self.augment_active and is_response:
            kind = self.inflight.pop(0) if self.inflight else b"?"
            if kind == b"int":
                self.log_frame(EVSE_TO_ESP, "swallowed", raw)
                return
        if self.cut_active:
            # A response lost in the cut still consumes its request's seq id, with or
            # without --augment, or every later response gets the previous one's.
            if is_response and self.strict and self.pending_seq:
                self.pending_seq.pop(0)
            self.log_frame(EVSE_TO_ESP, "dropped", raw)
            return
        if is_response and self.drop_n > 0:
            self.drop_n -= 1
            if self.strict and self.pending_seq:
                self.pending_seq.pop(0)
            self.log_frame(EVSE_TO_ESP, "dropped", raw)
            return
        if kind in REWRITTEN or (self.augment_active and line.startswith(b"$AT")):
            line = self._rewrite(kind if kind in REWRITTEN else b"$AT", line)
        out, add_term = line, term
        if self.strict:
            if not line:
                self.log_frame(EVSE_TO_ESP, "dropped", raw)
                return
            body, marker, chk = split_checksum(line)
            if is_response:
                seq = self.pending_seq.pop(0) if self.pending_seq else b""
                if seq:
                    body = body.rstrip() + b" " + seq
            if chk is not None or (is_response and seq):
                out = with_checksum(body)
            add_term = b"\r"
        if is_response and self.corrupt_next:
            self.corrupt_next = False
            body, marker, chk = split_checksum(out)
            good = checksum(body, marker)
            out = body + marker + b"%02X" % (good ^ 0x01)
        if is_response and self.delay_ms:
            await asyncio.sleep(self.delay_ms / 1000)
        await self._send(self.esp, EVSE_TO_ESP, out + add_term, "forwarded")
        if kind == b"$SC" and self.at_due:
            self.at_due = False
            await self._send_at()
        if self.ctl and self.ctl.sc_due:
            self.ctl.sc_due = False
            await self._send_internal_sc(self.ctl.applied)

    def _rewrite(self, kind: bytes, line: bytes) -> bytes:
        body, _, chk = split_checksum(line)
        rewrite = {b"$GG": self.ctl.rewrite_gg, b"$GE": self.ctl.rewrite_ge, b"$GS": self.ctl.rewrite_gs,
                   b"$GU": self.ctl.rewrite_gu, b"$GC": self.ctl.rewrite_gc, b"$AT": self.ctl.rewrite_at,
                   b"$GF": self.ctl.rewrite_gf, b"$GP": self.ctl.rewrite_gp,
                   b"$GV": self.ctl.rewrite_gv}[kind]
        body = rewrite(body)
        return body if chk is None else with_checksum(body)

    # ---- control -------------------------------------------------------
    async def _control_client(self, reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        try:
            while raw := await reader.readline():
                try:
                    reply = await self.command(raw.decode("utf-8", "replace").strip())
                except Exception as e:  # noqa: BLE001 - report to the control client
                    reply = f"err {e}"
                if reply is None:
                    break
                writer.write((reply + "\n").encode())
                await writer.drain()
        except OSError:
            pass
        finally:
            writer.close()

    def _side(self, name: str) -> tuple[Side, str]:
        if name == "esp":
            return self.esp, EVSE_TO_ESP
        if name == "evse":
            return self.evse, ESP_TO_EVSE
        raise ValueError("side must be esp or evse")

    async def _set_controller(self, cmd: str, words: list[str]) -> str:
        """The control commands that set the emulated controller up (augment)."""
        ctl, word = self.ctl, words[0] if words else ""
        amps = int(word) if word.isdigit() else 0
        before, state = ctl.applied, ctl.state
        if cmd == "fr-real" and words in (["on"], ["off"]):
            self.fr_real = word == "on"
        elif cmd == "fr-delay" and len(words) == 1:
            self.fr_boot_delay_s = float(word)
        elif cmd == "menu" and len(words) == 2 and ctl.menu(*words):
            pass
        elif cmd == "cable" and len(words) == 1 and (word in ("none", "short") or amps in CABLE_RATINGS):
            ctl.cable = None if word == "none" else amps  # "short" has no digits: 0
        elif cmd == "selftest" and words in (["ok"], ["fail"]):
            ctl.selftest_fails = word == "fail"
        elif cmd == "ground" and words in (["ok"], ["fail"]):
            ctl.ground_bad = word == "fail"
        elif cmd == "stuck-relay" and words == ["now"]:
            ctl.weld_relay()
        elif cmd == "stuck-relay" and words in (["on"], ["off"]):
            ctl.relay_stuck = word == "on"
            ctl.relay_welded = ctl.relay_welded and ctl.relay_stuck
        elif cmd == "overheat" and words in (["on"], ["off"], ["slow"]):
            ctl.overheat, ctl.overheat_slow = word != "off", word == "slow"
        elif cmd == "pp-build" and words in (["on"], ["off"]):
            ctl.pp_build = word == "on"
        elif cmd == "sa-build" and words in (["signed"], ["unsigned"]):
            ctl.sa_signed = word == "signed"
        elif cmd == "fc-build" and words in (["on"], ["off"]):
            ctl.fc_build = word == "on"
        elif cmd == "rgb-build" and words in (["on"], ["off"]):
            ctl.set_rgb_build(word == "on")
        elif cmd == "lcd-build" and words in (["on"], ["off"]):
            ctl.lcd_build = word == "on"
        elif cmd == "ammeter" and len(words) == 2 and all(w.removeprefix("-").isdigit() for w in words):
            ctl.ammeter = (int(words[0]), int(words[1]))
        elif cmd == "faults" and len(words) == 3 and all(w.isdigit() and int(w) <= 255 for w in words):
            ctl.faults = [int(w) for w in words]
        elif cmd == "version" and len(words) == 1:
            ctl.version = None if word == "off" else word.encode()
        elif cmd == "level" and words in (["1"], ["2"]):
            ctl.set_level(amps)
        elif cmd == "maximum" and len(words) == 1 and MIN_AMPS <= amps <= L2_MAX_AMPS:
            ctl.sc(amps, None)
        elif cmd == "hwmax" and words[1:] in ([], ["written"]) and MIN_AMPS <= amps <= L2_MAX_AMPS:
            ctl.set_hw_max(amps, written=len(words) == 2)
        else:
            return f"err usage: see the relay README for {cmd}"
        self.log_event(f"controller set: {cmd} {' '.join(words)}")
        if ctl.applied != before:
            await self._send_internal_sc(ctl.applied)
        if cmd == "overheat" and ctl.state != state:  # the main loop tells of it at once
            await self._send_at()
        return "ok"

    async def command(self, text: str) -> str | None:
        if not text:
            return "err empty command"
        cmd, _, rest = text.partition(" ")
        rest = rest.strip()
        try:
            if cmd == "drop":
                self.drop_n = int(rest)
            elif cmd == "delay":
                self.delay_ms = max(0, int(rest))
            elif cmd == "drop-write":
                if not self.ctl:
                    return "err augment off"
                self.drop_write = True
            elif cmd == "lose-fr":
                if not self.ctl or rest:
                    return "err usage: lose-fr (with --augment)"
                self.lose_fr = True
            elif cmd in SETUP_COMMANDS:
                if not self.ctl:
                    return "err augment off"
                return await self._set_controller(cmd, rest.split())
            elif cmd == "corrupt-next":
                self.corrupt_next = True
            elif cmd == "inject":
                name, _, line = rest.partition(" ")
                side, direction = self._side(name)
                if not line.startswith("$"):
                    return "err line must start with $"
                await self._send(side, direction, with_checksum(line.encode()) + b"\r", "injected")
            elif cmd == "garbage":
                name, _, hexs = rest.partition(" ")
                side, direction = self._side(name)
                await self._send(side, direction, bytes.fromhex(hexs.replace(" ", "")), "injected")
            elif cmd == "cut":
                secs = float(rest)
                if secs < 0:
                    return "err negative duration"
                self.cut_until = time.monotonic() + secs
                self.log_event(f"link cut for {secs:g}s")
            elif cmd == "strict":
                if rest not in ("on", "off"):
                    return "err usage: strict on|off"
                self.strict = rest == "on"
                self.pending_seq.clear()
                self.inflight.clear()
            elif cmd == "status":
                cut = max(0.0, self.cut_until - time.monotonic())
                return (f"ok esp={'up' if self.esp.connected else 'down'} "
                        f"evse={'up' if self.evse.connected else 'down'} "
                        f"strict={'on' if self.strict else 'off'} drop={self.drop_n} "
                        f"delay={self.delay_ms} drop_write={int(self.drop_write)} "
                        f"corrupt={int(self.corrupt_next)} cut={cut:.1f} "
                        f"augment={'on' if self.ctl else 'off'}")
            elif cmd == "state":
                if not self.ctl:
                    return "err augment off"
                return "ok " + self.ctl.state_text()
            elif cmd == "screen":
                if not self.ctl:
                    return "err augment off"
                return "ok " + json.dumps(self.ctl.screen())
            elif cmd == "hot":
                if not self.ctl:
                    return "err augment off"
                if rest != "off" and rest not in HOT_LEVELS:
                    return "err usage: hot half|quarter|off"
                amps = self.ctl.set_hot(rest)
                self.log_event(f"controller hot: {rest}")
                if amps is not None:
                    await self._send_internal_sc(amps)
                    await self._send_at()
            elif cmd == "reboot":
                if not self.ctl:
                    return "err augment off"
                words = rest.split()
                lock = {"lock": True, "nolock": False}
                options = {"volatile-hb", "no-ab"}
                if any(w not in lock and w not in options for w in words):
                    return "err usage: reboot [lock|nolock] [volatile-hb] [no-ab]"
                self.ctl.reboot(next((lock[w] for w in words if w in lock), None), "volatile-hb" in words)
                self.log_event(f"simulated controller reboot ({rest or 'boot lock unchanged'})")
                if "no-ab" not in words:  # `no-ab`: a lost reboot notice, the state is lost but the link is not told
                    await self._send_boot()
            elif cmd == "quit":
                return None
            else:
                return f"err unknown command {cmd}"
        except ValueError as e:
            return f"err {e}"
        return "ok"
