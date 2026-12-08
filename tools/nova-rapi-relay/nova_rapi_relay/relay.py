"""Core relay: connects as a TCP client to both ends and bridges RAPI lines."""
from __future__ import annotations

import asyncio
import re
import time

ESP_TO_EVSE = "ESP→EVSE"
EVSE_TO_ESP = "EVSE→ESP"
ASYNC_PREFIXES = (b"$AT", b"$AB", b"$AN", b"$WF")
MAX_CMD_LEN = 31
SEQ_RE = re.compile(rb"^:[0-9A-Fa-f]{2}$")
RECONNECT_S = 0.25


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
                 log_path: str | None = None, strict: bool = False) -> None:
        if control[0] not in ("127.0.0.1", "localhost"):
            raise ValueError("control interface may only bind 127.0.0.1")
        self.control_host = "127.0.0.1"
        self.control_port = control[1]
        self.esp = Side("esp", *esp)
        self.evse = Side("evse", *evse)
        self.strict = strict
        self.drop_n = 0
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

    # ---- ESP -> EVSE ---------------------------------------------------
    async def _on_esp_line(self, line: bytes, term: bytes) -> None:
        raw = line + term
        if self.cut_active:
            self.log_frame(ESP_TO_EVSE, "dropped", raw)
            return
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
        out = body if chk is None else with_checksum(body)
        if body.startswith(b"$"):
            self.pending_seq.append(seq or b"")
            del self.pending_seq[:-64]
        await self._send(self.evse, ESP_TO_EVSE, out + b"\r", "forwarded")

    # ---- EVSE -> ESP ---------------------------------------------------
    async def _on_evse_line(self, line: bytes, term: bytes) -> None:
        raw = line + term
        if self.cut_active:
            self.log_frame(EVSE_TO_ESP, "dropped", raw)
            return
        is_response = line.startswith((b"$OK", b"$NK"))
        if is_response and self.drop_n > 0:
            self.drop_n -= 1
            if self.strict and self.pending_seq:
                self.pending_seq.pop(0)
            self.log_frame(EVSE_TO_ESP, "dropped", raw)
            return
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
            elif cmd == "status":
                cut = max(0.0, self.cut_until - time.monotonic())
                return (f"ok esp={'up' if self.esp.connected else 'down'} "
                        f"evse={'up' if self.evse.connected else 'down'} "
                        f"strict={'on' if self.strict else 'off'} drop={self.drop_n} "
                        f"delay={self.delay_ms} corrupt={int(self.corrupt_next)} cut={cut:.1f}")
            elif cmd == "quit":
                return None
            else:
                return f"err unknown command {cmd}"
        except ValueError as e:
            return f"err {e}"
        return "ok"
