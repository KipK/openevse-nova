import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, describe, expect, it } from 'vitest';
import { fetchFiles, fetchVersion } from '../src/flash';
import { app, head } from './images';

const root = mkdtempSync(join(tmpdir(), 'site-files-'));
afterAll(() => rmSync(root, { recursive: true }));

function usb(mb: 4 | 16, extra?: number) {
  const bytes = Buffer.alloc(mb * 1048576, 0xff);
  bytes.set(head(mb), 0);
  bytes.set(app(), 0x10000);
  if (extra) bytes[extra] = 0;
  const path = join(root, `usb-${mb}-${extra ?? 0}.bin`);
  writeFileSync(path, bytes);
  return path;
}
const run = (...args: string[]) => execFileSync(new URL('../site-files.sh', import.meta.url).pathname, args, { stdio: 'pipe' });
const directory = () => {
  const dir = mkdtempSync(join(root, 'v-'));
  writeFileSync(join(dir, 'nova-esp32.bin'), app());
  return dir;
};
const local = (dir: string) => (async (url: string) => new Response(readFileSync(join(dir, url.replace('v/', ''))))) as typeof fetch;

describe('site-files.sh', () => {
  it('makes what the page downloads and accepts', async () => {
    const dir = directory();
    run(dir, usb(4), usb(16));
    const files = await fetchFiles('v', local(dir));
    expect(Object.keys(files).sort()).toEqual(['nova-esp32.bin', 'usb-head-16mb.bin', 'usb-head-4mb.bin']);
    for (const size of [4, 16] as const) expect((await fetchVersion('v', files, size, local(dir))).head).toEqual(head(size));
  });
  it('lists the application alone for a version without USB files', async () => {
    const dir = directory();
    run(dir);
    expect(Object.keys(await fetchFiles('v', local(dir)))).toEqual(['nova-esp32.bin']);
  });
  it('fails on a USB file that is not head and application', () => {
    expect(() => run(directory(), usb(4, 0x10100), usb(16))).toThrow(/are not the start/);
    expect(() => run(directory(), usb(4, 0x200000), usb(16))).toThrow(/holds more/);
    expect(() => run(directory(), usb(16), usb(4))).toThrow(/not a whole flash/);
  });
});
