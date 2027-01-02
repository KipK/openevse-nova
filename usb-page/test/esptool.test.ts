import { describe, expect, it, vi } from 'vitest';
import { anonymous, connect } from '../src/esptool';

const seen = vi.hoisted(() => ({ calls: [] as unknown[], fail: false }));

vi.mock('esptool-js', () => ({
  Transport: class { async disconnect() { seen.calls.push('disconnect'); } },
  ESPLoader: class {
    chip = { CHIP_NAME: 'ESP32', getChipRevision: async () => 3 };
    constructor(private options: { terminal: { write(t: string): void; writeLine(t: string): void } }) {}
    async main(mode: string) {
      seen.calls.push(mode);
      this.options.terminal.write('Connecting');
      this.options.terminal.writeLine('...');
      this.options.terminal.writeLine('MAC: 24:0a:c4:00:01:02');
      if (seen.fail) throw new Error('no sync');
    }
    async detectFlashSize() { return '16MB'; }
    async writeFlash(options: unknown) { seen.calls.push(options); }
  },
}));

describe('the esptool-js adapter', () => {
  it('connects without a reset, keeps the MAC out of the log and changes nothing of an image', async () => {
    seen.calls = [];
    const lines: string[] = [];
    const board = await connect({} as SerialPort, (line) => lines.push(line));
    expect([board.chip, board.flashMB, board.revision]).toEqual(['ESP32', 16, 3]);
    await board.write(0, new Uint8Array(4));
    expect(lines).toEqual(['Connecting...']);
    expect(seen.calls).toEqual(['no_reset', expect.objectContaining({
      fileArray: [{ address: 0, data: new Uint8Array(4) }], flashMode: 'keep', flashFreq: 'keep', flashSize: 'keep', eraseAll: false,
    })]);
  });
  it('releases the port when the board does not answer', async () => {
    seen.calls = [];
    seen.fail = true;
    await expect(connect({} as SerialPort, () => {})).rejects.toThrow('no sync');
    expect(seen.calls).toEqual(['no_reset', 'disconnect']);
  });
  it('masks an address that comes without its label', () => {
    expect(anonymous('board aa:BB:cc:00:11:22 here')).toBe('board xx:xx:xx:xx:xx:xx here');
  });
});
