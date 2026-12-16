import asyncio
import functools
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))

from nova_rapi_relay import Relay, with_checksum  # noqa: E402


def arun(fn):
    """Run an async test body in its own event loop (no pytest plugin needed)."""
    @functools.wraps(fn)
    def wrapper(**kw):
        asyncio.run(asyncio.wait_for(fn(**kw), 60))
    return wrapper


class Endpoint:
    """Fake TCP server standing in for esp-emu's UART or the simulator."""

    def __init__(self) -> None:
        self.rx = bytearray()
        self.writer = None
        self.server = None
        self.port = 0
        self.connected = asyncio.Event()

    async def start(self, port: int = 0) -> None:
        self.server = await asyncio.start_server(self._client, "127.0.0.1", port)
        self.port = self.server.sockets[0].getsockname()[1]

    async def _client(self, reader, writer) -> None:
        self.writer = writer
        self.connected.set()
        try:
            while data := await reader.read(4096):
                self.rx += data
        except OSError:
            pass

    async def send(self, data: bytes) -> None:
        self.writer.write(data)
        await self.writer.drain()

    async def disconnect(self) -> None:
        self.connected.clear()
        self.writer.close()
        self.server.close()
        await self.server.wait_closed()

    async def wait_rx(self, needle: bytes, timeout: float = 3.0) -> bool:
        end = asyncio.get_running_loop().time() + timeout
        while asyncio.get_running_loop().time() < end:
            if needle in self.rx:
                return True
            await asyncio.sleep(0.01)
        return needle in self.rx

    async def stop(self) -> None:
        if self.writer:
            self.writer.close()
        self.server.close()


class Rig:
    def __init__(self, strict: bool = False, log_path: str | None = None, augment: bool = False,
                 clock=None, **relay_kw) -> None:
        self.augment, self.clock, self.relay_kw = augment, clock, relay_kw
        self.esp, self.evse = Endpoint(), Endpoint()
        self.strict, self.log_path = strict, log_path

    async def __aenter__(self):
        await self.esp.start()
        await self.evse.start()
        self.relay = Relay(("127.0.0.1", self.esp.port), ("127.0.0.1", self.evse.port),
                           ("127.0.0.1", 0), self.log_path, self.strict,
                           augment=self.augment, **({"clock": self.clock} if self.clock else {}), **self.relay_kw)
        await self.relay.start()
        await asyncio.wait_for(asyncio.gather(self.esp.connected.wait(), self.evse.connected.wait()), 5)
        return self

    async def __aexit__(self, *exc):
        await self.relay.stop()
        await self.esp.stop()
        await self.evse.stop()

    async def ctl(self, cmd: str) -> str:
        r, w = await asyncio.open_connection("127.0.0.1", self.relay.control_port)
        w.write(cmd.encode() + b"\n")
        await w.drain()
        reply = (await r.readline()).decode().strip()
        w.close()
        return reply

    @staticmethod
    def frame(body: str) -> bytes:
        return with_checksum(body.encode()) + b"\r"
