// Made-up images in the shape of the real ones; the two tables are espflash's own output from partitions/*.csv.
import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
// Names written out: Playwright loads this file without Vite, so it imports no code of the page.
import type { Size } from '../src/table';

export const table = (size: Size) => new Uint8Array(readFileSync(new URL(`./fixtures/table-${size}mb.bin`, import.meta.url)));

export function app(version = '0.0.0+v1.0.0', project = 'nova-esp32', length = 300_000) {
  const image = Uint8Array.from({ length }, (_, i) => i % 251);
  image.fill(0, 0, 112);
  image[0] = 0xe9;
  image[15] = 100; // starts on chips of v1.0 and later, as Nova's
  new DataView(image.buffer).setUint32(32, 0xabcd5432, true);
  image.set(new TextEncoder().encode(version), 48);
  image.set(new TextEncoder().encode(project), 80);
  return image;
}

export function head(size: Size) {
  const bytes = new Uint8Array(0x10000).fill(0xff);
  bytes.set([0xe9, 3, 2, size === 4 ? 0x20 : 0x40], 0x1000);
  bytes.set(table(size), 0x8000);
  return bytes;
}

const sha256 = (bytes: Uint8Array) => createHash('sha256').update(bytes).digest('hex');

/** The files of one version of the site, `files.json` included. */
export function version(heads = true, image = app()) {
  const files: Record<string, Uint8Array> = { 'nova-esp32.bin': image, ...(heads && { 'usb-head-4mb.bin': head(4), 'usb-head-16mb.bin': head(16) }) };
  files['files.json'] = new TextEncoder().encode(JSON.stringify(Object.fromEntries(Object.entries(files).map(([name, bytes]) => [name, sha256(bytes)]))));
  return files;
}
