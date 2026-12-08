"""Fake ESP UART endpoint: TCP server on 127.0.0.1:5556 (what esp-emu --uart1-tcp provides).

Waits for the relay to connect, sends `$GV :01^XX` and `$GS :02^XX` (checksums computed),
prints every reply line, exits 0 if both get a $OK reply, 1 otherwise.
"""
import asyncio
import sys

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 5556


def frame(body: bytes) -> bytes:
    x = 0
    for b in body:
        x ^= b
    return body + b"^%02X\r" % x


async def main() -> int:
    got = bytearray()
    connected = asyncio.Event()

    async def client(reader, writer):
        for cmd in (b"$GV :01", b"$GS :02"):
            await asyncio.sleep(0.5)
            print("ESP  ->", frame(cmd), flush=True)
            writer.write(frame(cmd))
            await writer.drain()
        try:
            while data := await asyncio.wait_for(reader.read(4096), 3):
                got.extend(data)
                print("ESP  <-", bytes(data), flush=True)
        except asyncio.TimeoutError:
            pass
        connected.set()

    server = await asyncio.start_server(client, "127.0.0.1", PORT)
    print(f"fake ESP listening on 127.0.0.1:{PORT}", flush=True)
    await asyncio.wait_for(connected.wait(), 60)
    server.close()
    return 0 if got.count(b"$OK") >= 2 else 1


sys.exit(asyncio.run(main()))
