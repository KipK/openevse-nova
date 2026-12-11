"""A minimal RFC 6455 client for the L2 tests of `/api/v1/events` (task 5.8): the opening handshake over a plain
socket, masked client frames, unmasked server frames. Standard library only (the L2 venv has pytest alone), and
small on purpose: it reads what Nova sends (text, ping, pong, close) and nothing fancier (no extensions, no
fragmented server messages: Nova sends each message as one frame).

The socket is exposed (`sock`) so a test can stop reading, read a few bytes at a time, or shrink its receive
buffer before connecting (`rcvbuf`), which is how the write-deadline scenarios make Nova's frames block."""
import base64
import hashlib
import json
import os
import socket
import struct
import time

OP_TEXT, OP_BINARY, OP_CLOSE, OP_PING, OP_PONG = 0x1, 0x2, 0x8, 0x9, 0xA


class HandshakeRefused(Exception):
    """The server answered the upgrade with something other than 101: `status` and the JSON body (or None)."""

    def __init__(self, status: int, body):
        super().__init__(f"upgrade refused: {status} {body}")
        self.status = status
        self.body = body


class Closed(Exception):
    """The connection ended: EOF, a reset, or a close frame (`code`)."""

    def __init__(self, how: str, code: int | None = None):
        super().__init__(how if code is None else f"{how} {code}")
        self.how = how
        self.code = code


class WsClient:
    def __init__(self, sock: socket.socket, leftover: bytes):
        self.sock = sock
        self._buf = leftover

    # --- connection -------------------------------------------------------------------------------------------

    @classmethod
    def connect(cls, port: int, *, host: str, path: str = "/api/v1/events", origin: str | None = None,
                rcvbuf: int | None = None, timeout: float = 10.0, extra: dict[str, str] | None = None) -> "WsClient":
        sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        if rcvbuf is not None:
            # Before connect, so the advertised window is small from the SYN on.
            sock.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, rcvbuf)
        sock.settimeout(timeout)
        try:
            sock.connect(("127.0.0.1", port))
            key = base64.b64encode(os.urandom(16)).decode()
            headers = {"Host": host, "Upgrade": "websocket", "Connection": "Upgrade",
                       "Sec-WebSocket-Key": key, "Sec-WebSocket-Version": "13"}
            if origin is not None:
                headers["Origin"] = origin
            headers.update(extra or {})
            request = f"GET {path} HTTP/1.1\r\n" + "".join(f"{k}: {v}\r\n" for k, v in headers.items()) + "\r\n"
            sock.sendall(request.encode())
            head = b""
            while b"\r\n\r\n" not in head:
                chunk = sock.recv(4096)
                if not chunk:
                    raise Closed("eof during the handshake")
                head += chunk
            head, rest = head.split(b"\r\n\r\n", 1)
            lines = head.decode("latin-1").split("\r\n")
            status = int(lines[0].split()[1])
            fields = {k.strip().lower(): v.strip() for k, v in (line.split(":", 1) for line in lines[1:] if ":" in line)}
            if status != 101:
                length = int(fields.get("content-length", "0"))
                while len(rest) < length:
                    chunk = sock.recv(4096)
                    if not chunk:
                        break
                    rest += chunk
                body = json.loads(rest[:length]) if length and fields.get("content-type", "").startswith(
                    "application/json") else None
                raise HandshakeRefused(status, body)
            expected = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode())
                                        .digest()).decode()
            assert fields.get("sec-websocket-accept") == expected, fields
            assert fields.get("upgrade", "").lower() == "websocket", fields
            return cls(sock, rest)
        except BaseException:
            sock.close()
            raise

    def close(self):
        try:
            self.sock.close()
        except OSError:
            pass

    # --- frames -----------------------------------------------------------------------------------------------

    def send(self, opcode: int, payload: bytes = b"", *, timeout: float | None = None):
        """One final, masked frame (clients must mask, RFC 6455 5.3)."""
        mask = os.urandom(4)
        n = len(payload)
        if n <= 125:
            header = struct.pack("!BB", 0x80 | opcode, 0x80 | n)
        elif n <= 0xFFFF:
            header = struct.pack("!BBH", 0x80 | opcode, 0x80 | 126, n)
        else:
            header = struct.pack("!BBQ", 0x80 | opcode, 0x80 | 127, n)
        masked = bytes(b ^ mask[i % 4] for i, b in enumerate(payload))
        if timeout is not None:
            self.sock.settimeout(timeout)
        self.sock.sendall(header + mask + masked)

    def _read(self, n: int, deadline: float) -> bytes:
        while len(self._buf) < n:
            left = deadline - time.monotonic()
            if left <= 0:
                raise TimeoutError(f"no complete frame within the timeout ({len(self._buf)} of {n} bytes)")
            self.sock.settimeout(left)
            try:
                chunk = self.sock.recv(65536)
            except ConnectionResetError as e:
                raise Closed("reset") from e
            if not chunk:
                raise Closed("eof")
            self._buf += chunk
        out, self._buf = self._buf[:n], self._buf[n:]
        return out

    def recv_frame(self, timeout: float = 10.0) -> tuple[int, bytes]:
        """(opcode, payload) of the next server frame."""
        deadline = time.monotonic() + timeout
        b0, b1 = self._read(2, deadline)
        assert b0 & 0x80, "Nova sends every message as one final frame"
        assert not b1 & 0x80, "server frames are never masked"
        n = b1 & 0x7F
        if n == 126:
            (n,) = struct.unpack("!H", self._read(2, deadline))
        elif n == 127:
            (n,) = struct.unpack("!Q", self._read(8, deadline))
        return b0 & 0x0F, self._read(n, deadline)

    def recv_json(self, timeout: float = 10.0) -> dict:
        """The next text message, parsed; pongs are skipped; a close frame raises `Closed`."""
        deadline = time.monotonic() + timeout
        while True:
            opcode, payload = self.recv_frame(max(0.0, deadline - time.monotonic()))
            if opcode == OP_TEXT:
                return json.loads(payload)
            if opcode == OP_CLOSE:
                code = struct.unpack("!H", payload[:2])[0] if len(payload) >= 2 else None
                raise Closed("close", code)

    def ping(self, payload: bytes = b"nova", timeout: float = 10.0) -> None:
        """Send a ping and wait for its pong (text messages on the way are skipped)."""
        self.send(OP_PING, payload)
        deadline = time.monotonic() + timeout
        while True:
            opcode, data = self.recv_frame(max(0.0, deadline - time.monotonic()))
            if opcode == OP_PONG and data == payload:
                return
            if opcode == OP_CLOSE:
                raise Closed("close")
