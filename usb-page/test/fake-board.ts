// A board whose flash is held in memory: writes erase their sectors as the stub does.
import type { Board } from '../src/board';

export interface Fake {
  chip?: string;
  flashMB?: number;
  revision?: number;
  /** The call that fails, part of it done: "erase", or "write@<address>". */
  failAt?: string;
}

export class FakeBoard implements Board {
  chip: string;
  flashMB: number | undefined;
  revision: number;
  failAt: string | undefined;
  flash: Uint8Array;
  calls: string[] = [];
  closed = false;

  constructor({ chip = 'ESP32', flashMB = 4, revision = 3, failAt }: Fake = {}) {
    this.chip = chip;
    this.flashMB = flashMB || undefined;
    this.revision = revision;
    this.failAt = failAt;
    this.flash = new Uint8Array((flashMB || 4) * 1048576).fill(0xff);
  }

  put(address: number, data: Uint8Array) {
    this.flash.set(data, address);
    return this;
  }

  async read(address: number, size: number) {
    this.calls.push(`read@${address.toString(16)}`);
    return this.flash.slice(address, address + size);
  }

  async eraseAll() {
    this.calls.push('erase');
    if (this.failAt === 'erase') {
      this.flash.fill(0xff, 0, this.flash.length / 2);
      throw new Error('cable out');
    }
    this.flash.fill(0xff);
  }

  async write(address: number, data: Uint8Array, progress?: (done: number, total: number) => void) {
    const call = `write@${address.toString(16)}`;
    this.calls.push(call);
    if (address + data.length > this.flash.length) throw new Error('beyond the flash');
    this.flash.fill(0xff, address, Math.ceil((address + data.length) / 4096) * 4096);
    const failing = this.failAt === call;
    this.put(address, failing ? data.subarray(0, data.length >> 1) : data);
    progress?.(failing ? data.length >> 1 : data.length, data.length);
    if (failing) throw new Error('cable out');
  }

  async close() {
    this.closed = true;
  }
}
