// The adapter on the real library, over a scripted serial port that answers as a stub already running on an ESP32.
import { describe, expect, it } from 'vitest';
import { createHash } from 'node:crypto';
import { connect } from '../src/esptool';

const word = (n: number) => [n & 255, (n >>> 8) & 255, (n >>> 16) & 255, (n >>> 24) & 255];
const ESP32_MAGIC = 0x00f01d83;

function scriptedPort(flash: Uint8Array) {
  const ops: number[] = [];
  const registers: Record<number, number> = {
    0x40001000: ESP32_MAGIC,
    0x3ff5a00c: 1 << 15, // efuse word 3: chip revision 1
    0x3ff40014: 347, // the UART divider, from which the crystal is told
    0x3ff42080: 0x164020, // what the flash chip answers: 4 MB
  };
  let send: (bytes: number[]) => void;
  let reading: Uint8Array | undefined; // the region that a READ_FLASH is sending
  const slip = (data: ArrayLike<number>) => send([0xc0, ...Array.from(data).flatMap((b) => (b === 0xc0 ? [0xdb, 0xdc] : b === 0xdb ? [0xdb, 0xdd] : [b])), 0xc0]);
  const reply = (op: number, value = 0, data = [0, 0]) => slip([1, op, data.length, 0, ...word(value), ...data]);

  function receive(frame: Uint8Array) {
    const packet: number[] = [];
    for (let i = 1; i < frame.length - 1; i++) packet.push(frame[i] === 0xdb ? (frame[++i] === 0xdc ? 0xc0 : 0xdb) : frame[i]!);
    if (reading) {
      // The acknowledgement of the data: the digest ends the read.
      slip(createHash('md5').update(reading).digest());
      reading = undefined;
      return;
    }
    const op = packet[1]!;
    const view = new DataView(new Uint8Array(packet.slice(8)).buffer);
    ops.push(op);
    if (op === 0x08) for (let i = 0; i < 8; i++) reply(op);
    else if (op === 0x14) reply(0, 0, [1, 5]); // no security info on the classic ESP32
    else if (op === 0x0a) reply(op, registers[view.getUint32(0, true)] ?? 0);
    else if (op === 0xd2) {
      const [address, size] = [view.getUint32(0, true), view.getUint32(4, true)];
      reply(op);
      reading = flash.slice(address, address + size);
      slip(reading);
    } else {
      if (op === 0xd0) flash.fill(0xff);
      reply(op);
    }
  }

  const port = {
    readable: null as ReadableStream<Uint8Array> | null,
    writable: null as WritableStream<Uint8Array> | null,
    async open() {
      this.readable = new ReadableStream({ start: (controller) => void (send = (bytes) => controller.enqueue(new Uint8Array(bytes))) });
      this.writable = new WritableStream({ write: receive });
    },
    async close() {},
    async setSignals() {},
    getInfo: () => ({}),
  };
  return { port: port as unknown as SerialPort, ops };
}

describe('the esptool-js adapter on the library itself', () => {
  it('connects, tells the chip and the flash, reads and erases', async () => {
    const flash = Uint8Array.from({ length: 0x2000 }, (_, i) => i % 256);
    const { port, ops } = scriptedPort(flash);
    const board = await connect(port, () => {});
    expect([board.chip, board.revision, board.flashMB]).toEqual(['ESP32', 1, 4]);
    expect(await board.read(0x100, 0xc00)).toEqual(flash.slice(0x100, 0xd00));
    await board.eraseAll();
    expect(flash.every((byte) => byte === 0xff)).toBe(true);
    // Neither a stub upload (memory commands) nor a change of speed.
    expect(ops.filter((op) => [0x05, 0x07, 0x0f].includes(op))).toEqual([]);
    await board.close();
  }, 20_000);
});
