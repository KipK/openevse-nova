import { describe, expect, it } from 'vitest';
import { APP, fetchFiles, fetchVersion, inspect, install, mayBeOlder, OTADATA, Refused, update, type Step } from '../src/flash';
import { knownTable, parseTable, tables, type Size } from '../src/table';
import { FakeBoard } from './fake-board';
import { app, head, table, version } from './images';

const site = (files: Record<string, Uint8Array>) => (async (url: string | URL | Request) => {
  const bytes = files[String(url).replace('v/', '')];
  return bytes ? new Response(bytes.slice()) : new Response(null, { status: 404 });
}) as typeof fetch;

const download = async (size?: Size, files = version()) => fetchVersion('v', await fetchFiles('v', site(files)), size, site(files));
const code = async (action: Promise<unknown>) => action.then(() => 'accepted', (error) => (error as Refused).code ?? String(error));

const SETTINGS = 0x9000;
const otadata = (sequence: number) => {
  const bytes = new Uint8Array(0x2000).fill(0xff);
  new DataView(bytes.buffer).setUint32(0x1000, sequence, true);
  return bytes;
};
/** A board running Nova or another firmware, with settings, a file partition and `otadata` on the second slot. */
function used(size: Size, flashMB: number = size, project = 'nova-esp32') {
  const slot = tables[size].filter((entry) => entry.type === 0)[1]!.offset;
  const data = tables[size].find((entry) => entry.name === 'spiffs')!.offset;
  return new FakeBoard({ flashMB })
    .put(0, head(size)).put(SETTINGS, new Uint8Array(0x5000).fill(7)).put(data, new Uint8Array(100).fill(9))
    .put(APP, app('old', 'slot-a')).put(slot, app('0.9', project)).put(OTADATA, otadata(2));
}

/** What a USB file of the release holds. */
function usbFile(size: Size) {
  const file = new Uint8Array(size * 1048576).fill(0xff);
  file.set(head(size), 0);
  file.set(app(), APP);
  return file;
}

describe('tables', () => {
  it('reads the binary tables that espflash makes from the CSV files', () => {
    for (const size of [4, 16] as const) {
      expect(parseTable(table(size))).toEqual(tables[size]);
      expect(knownTable(table(size))).toBe(size);
    }
  });
  it('knows no table that differs by one entry', () => {
    for (const at of [4, 8, 12, 2 * 32 + 5, 4 * 32 + 2]) {
      const changed = table(4);
      changed[at]! ^= 1;
      expect(knownTable(changed)).toBeUndefined();
    }
    expect(knownTable(table(4).subarray(0, 5 * 32))).toBeUndefined();
    const extra = table(4);
    extra.copyWithin(6 * 32, 0, 32);
    expect(knownTable(extra)).toBeUndefined();
  });
});

describe('inspect', () => {
  it('says what is on the board, from the slot that starts', async () => {
    expect(await inspect(used(4))).toMatchObject({ size: 4, table: 4, updatable: true, firmware: { name: 'nova-esp32', version: '0.9' } });
    expect(await inspect(used(16, 16, 'arduino-lib-builder'))).toMatchObject({ table: 16, firmware: { name: 'arduino-lib-builder' } });
    // A 16 MB board flashed with the 4 MB layout may be updated.
    expect(await inspect(used(4, 16))).toMatchObject({ size: 16, table: 4, updatable: true });
  });
  it('takes the first slot when otadata is blank', async () => {
    expect((await inspect(used(4).put(OTADATA, new Uint8Array(0x2000).fill(0xff)))).firmware?.name).toBe('slot-a');
  });
  it('offers no update without a known table and a bootloader, and writes nothing', async () => {
    const empty = new FakeBoard();
    expect(await inspect(empty)).toMatchObject({ table: undefined, empty: true, updatable: false });
    const unknown = used(4).put(0x8000 + 4, new Uint8Array([1]));
    expect(await inspect(unknown)).toMatchObject({ table: undefined, empty: false, updatable: false });
    const headless = used(4).put(0x1000, new Uint8Array([0xff]));
    expect(await inspect(headless)).toMatchObject({ table: 4, updatable: false });
    expect(await inspect(used(16, 16).put(0, head(4)))).toMatchObject({ table: 4 });
    expect(await inspect(new FakeBoard().put(0x8000, table(16)))).toMatchObject({ table: undefined, updatable: false });
    await expect(update(unknown, await inspect(unknown), { app: app() }, () => {})).rejects.toThrow('not_updatable');
    expect([empty, unknown, headless].flatMap((board) => board.calls).filter((call) => !call.startsWith('read'))).toEqual([]);
  });
  it('refuses another chip, an unread flash and other flash sizes', async () => {
    expect(await code(inspect(new FakeBoard({ chip: 'ESP32-S3' })))).toBe('chip');
    expect(await code(inspect(new FakeBoard({ flashMB: 0 })))).toBe('flash');
    for (const flashMB of [0.5, 2, 8, 32]) expect(await code(inspect(new FakeBoard({ flashMB })))).toBe('size');
  });
});

describe('what is compared', () => {
  it('refuses a chip older than the image says, before any write', async () => {
    const board = used(4);
    const found = await inspect(board);
    board.revision = 0;
    const files = (await download(4)) as { app: Uint8Array; head: Uint8Array };
    expect(await code(update(board, found, files, () => {}))).toBe('revision');
    expect(await code(install(board, files, () => {}))).toBe('revision');
    expect(board.calls.filter((call) => !call.startsWith('read'))).toEqual([]);
    // 301: the major revision is what the library can tell.
    files.app.set([0x2d, 0x01], 15);
    board.revision = 1;
    expect(await code(install(board, files, () => {}))).toBe('revision');
    board.revision = 3;
    expect(await code(install(board, files, () => {}))).toBe('accepted');
  });
  it('warns of a version that is older or cannot be compared', () => {
    const older = (chosen: string, installed = 'v1.2.0') => mayBeOlder(`0.0.0+${installed}`, chosen);
    expect(['v1.1.9', 'v1.2.0-beta.3', 'abc1234'].map((name) => older(name))).toEqual([true, true, true]);
    expect(['v1.2.0', 'v1.2.1', 'v1.10.0', 'v2.0.0-beta.1'].map((name) => older(name))).toEqual([false, false, false, false]);
    expect(older('v1.2.0', 'v1.2.0-beta.3')).toBe(false);
    expect(older('v1.2.0', 'abc1234-dirty')).toBe(true);
    expect(older('abc1234', 'abc1234')).toBe(false);
  });
});

describe('download', () => {
  it('checks every file before it is used', async () => {
    for (const name of ['nova-esp32.bin', 'usb-head-4mb.bin']) {
      const files: Record<string, Uint8Array> = version();
      files[name] = files[name]!.slice();
      files[name][200] ^= 1;
      expect(await code(download(4, files))).toBe('damaged');
      delete files[name];
      expect(await code(download(4, files))).toBe('download');
    }
    expect(await code(fetchFiles('v', site({})))).toBe('download');
    expect(await code(fetchFiles('v', (() => Promise.reject(new Error())) as typeof fetch))).toBe('download');
  });
  it('refuses a file that is not what its name says, with the right sum', async () => {
    expect(await code(download(undefined, version(true, app('1', 'other'))))).toBe('damaged');
    expect(await code(download(undefined, version(true, app('1', 'nova-esp32', 0x1e0001))))).toBe('damaged');
    const otherChip = app();
    otherChip[12] = 9;
    expect(await code(download(undefined, version(true, otherChip)))).toBe('damaged');
    const files: Record<string, Uint8Array> = version();
    const swapped: Record<string, Uint8Array> = { ...files, 'usb-head-4mb.bin': files['usb-head-16mb.bin']! };
    swapped['files.json'] = new TextEncoder().encode(new TextDecoder().decode(files['files.json'])
      .replace(/"usb-head-4mb.bin":"\w+"/, `"usb-head-4mb.bin":"${JSON.parse(new TextDecoder().decode(files['files.json']))['usb-head-16mb.bin']}"`));
    expect(await code(download(4, swapped))).toBe('damaged');
  });
});

describe('install from zero', () => {
  for (const size of [4, 16] as const) {
    it(`leaves a ${size} MB board as the USB file of the release would`, async () => {
      const board = used(4, size);
      const steps: Step[] = [];
      await install(board, (await download(size)) as Required<Awaited<ReturnType<typeof download>>>, (step) => step !== steps.at(-1) && steps.push(step));
      expect(Buffer.from(board.flash).equals(usbFile(size))).toBe(true);
      // What makes the board start is written last.
      expect(board.calls).toEqual(['erase', 'write@10000', 'write@0']);
      expect(steps).toEqual(['erase', 'app', 'head']);
    });
  }
  for (const failAt of ['erase', 'write@10000', 'write@0']) {
    it(`cut at ${failAt}: stops there, and a second run succeeds`, async () => {
      const board = used(4);
      board.failAt = failAt;
      const files = (await download(4)) as { app: Uint8Array; head: Uint8Array };
      await expect(install(board, files, () => {})).rejects.toThrow('cable out');
      expect(board.calls.at(-1)).toBe(failAt === 'erase' ? 'erase' : failAt);
      board.failAt = undefined;
      await inspect(board);
      await install(board, files, () => {});
      expect(Buffer.from(board.flash).equals(usbFile(4))).toBe(true);
    });
  }
});

describe('update', () => {
  for (const size of [4, 16] as const) {
    it(`writes the application and otadata alone on ${size} MB`, async () => {
      const board = used(size);
      const before = board.flash.slice();
      await update(board, await inspect(board), await download(), () => {});
      const expected = before.slice();
      const end = APP + app().length;
      expected.fill(0xff, APP, Math.ceil(end / 4096) * 4096);
      expected.set(app(), APP);
      expected.fill(0xff, OTADATA, OTADATA + 0x2000);
      expect(Buffer.from(board.flash).equals(expected)).toBe(true);
    });
  }
  it('leaves otadata alone when the application is not verified', async () => {
    const board = used(4);
    const found = await inspect(board);
    board.failAt = 'write@10000';
    await expect(update(board, found, await download(), () => {})).rejects.toThrow('cable out');
    expect(board.flash.slice(OTADATA, OTADATA + 0x2000)).toEqual(otadata(2));
    expect(board.flash.slice(SETTINGS, OTADATA).every((byte) => byte === 7)).toBe(true);
  });
  it('names the step before its first byte, so that a failure says the right state', async () => {
    const board = used(4);
    const found = await inspect(board);
    const steps: Step[] = [];
    board.write = async () => { throw new Error('cable out'); };
    await expect(update(board, found, await download(), (step) => steps.push(step))).rejects.toThrow('cable out');
    expect(steps).toEqual(['app']);
  });
  it('can be run again after a cut at each step', async () => {
    for (const failAt of ['write@10000', 'write@e000']) {
      const board = used(4);
      board.failAt = failAt;
      await expect(update(board, await inspect(board), await download(), () => {})).rejects.toThrow('cable out');
      board.failAt = undefined;
      const found = await inspect(board);
      expect(found.updatable).toBe(true);
      await update(board, found, await download(), () => {});
      expect(board.flash.slice(OTADATA, OTADATA + 0x2000).every((byte) => byte === 0xff)).toBe(true);
    }
  });
});
