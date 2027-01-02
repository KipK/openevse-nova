/** The flashing logic: what is on a board, what may be written to it, and in which order. */
import type { Board } from './board';
import { knownTable, parseTable, tables, type Size } from './table';

export const APP = 0x10000;
export const OTADATA = 0xe000;
const OTADATA_SIZE = 0x2000;
const BOOTLOADER = 0x1000;
const TABLE = 0x8000;
const TABLE_SIZE = 0xc00;
const HEAD_SIZE = APP;
const PROJECT = 'nova-esp32';

export const APP_FILE = 'nova-esp32.bin';
export const headFile = (size: Size) => `usb-head-${size}mb.bin`;

/** `code` is a text of the page: `error.<code>`. */
export class Refused extends Error {
  constructor(readonly code: 'chip' | 'flash' | 'size' | 'revision' | 'download' | 'damaged' | 'not_updatable') {
    super(code);
  }
}

const blank = (bytes: Uint8Array) => bytes.every((byte) => byte === 0xff);
const text = (bytes: Uint8Array) => new TextDecoder().decode(bytes).replace(/\0.*$/s, '').replace(/[^ -~]/g, '?');

export interface Firmware { name: string; version: string }

/** The descriptor that ESP-IDF images carry: magic at 32, version at 48, project name at 80. */
export function descriptor(image: Uint8Array): Firmware | undefined {
  if (image.length < 112 || image[0] !== 0xe9 || new DataView(image.buffer, image.byteOffset).getUint32(32, true) !== 0xabcd5432) return;
  return { version: text(image.subarray(48, 80)), name: text(image.subarray(80, 112)) };
}

export interface Found {
  size: Size;
  /** The table of Nova on the board, if it is one of them. */
  table: Size | undefined;
  /** Nothing at all where the table goes. */
  empty: boolean;
  firmware: Firmware | undefined;
  /** An application may be written and the rest kept. */
  updatable: boolean;
}

/** Reads the board and refuses what is not a classic ESP32 of 4 or 16 MB. Writes nothing. */
export async function inspect(board: Board): Promise<Found> {
  if (board.chip !== 'ESP32') throw new Refused('chip');
  const size = board.flashMB;
  if (size === undefined) throw new Refused('flash');
  if (size !== 4 && size !== 16) throw new Refused('size');
  const raw = await board.read(TABLE, TABLE_SIZE);
  const known = knownTable(raw);
  // A 16 MB table cannot serve a 4 MB flash.
  const table = known !== undefined && known <= size ? known : undefined;
  let firmware: Firmware | undefined;
  let updatable = false;
  if (table) {
    const slots = tables[table].filter((entry) => entry.type === 0);
    const ota = await board.read(OTADATA, OTADATA_SIZE);
    const view = new DataView(ota.buffer, ota.byteOffset);
    // The higher sequence number of the two records names the slot that starts.
    const sequence = Math.max(0, ...[0, 0x1000].map((at) => view.getUint32(at, true)).filter((n) => n !== 0xffffffff));
    const slot = slots[sequence ? (sequence - 1) % slots.length : 0]!;
    firmware = descriptor(await board.read(slot.offset, 112));
    updatable = (await board.read(BOOTLOADER, 16))[0] === 0xe9;
  }
  return { size, table, empty: !parseTable(raw).length && blank(raw), firmware, updatable };
}

export interface Version {
  app: Uint8Array;
  /** Present for an installation from zero. */
  head?: Uint8Array;
}

/** `files.json` of a version: the SHA-256 of each of its files, by name. */
export type Files = Record<string, string>;

export async function fetchFiles(base: string, fetcher: typeof fetch = fetch): Promise<Files> {
  try {
    const answer = await fetcher(`${base}/files.json`, { cache: 'no-cache' });
    if (answer.ok) return (await answer.json()) as Files;
  } catch { /* one refusal for every way to fail */ }
  throw new Refused('download');
}

async function fetchFile(base: string, name: string, files: Files, fetcher: typeof fetch): Promise<Uint8Array> {
  let bytes: Uint8Array<ArrayBuffer>;
  try {
    const answer = await fetcher(`${base}/${name}`, { cache: 'no-cache' });
    if (!answer.ok) throw new Refused('download');
    bytes = new Uint8Array(await answer.arrayBuffer());
  } catch {
    throw new Refused('download');
  }
  const hash = [...new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))].map((b) => b.toString(16).padStart(2, '0')).join('');
  if (hash !== files[name]) throw new Refused('damaged');
  return bytes;
}

/** Every file needed, downloaded and checked before the board is touched. `size` is set for an installation. */
export async function fetchVersion(base: string, files: Files, size?: Size, fetcher: typeof fetch = fetch): Promise<Version> {
  const app = await fetchFile(base, APP_FILE, files, fetcher);
  // The chip of the image header: 0 is the classic ESP32. The smallest slot is the 4 MB one.
  const slot = tables[4].find((entry) => entry.type === 0)!.size;
  if (descriptor(app)?.name !== PROJECT || app[12] !== 0 || app[13] !== 0 || app.length > slot) throw new Refused('damaged');
  if (!size) return { app };
  const head = await fetchFile(base, headFile(size), files, fetcher);
  // The head of the other board would give it the wrong table: read back the three things that tell.
  const ok = head.length === HEAD_SIZE && head[BOOTLOADER] === 0xe9 && head[BOOTLOADER + 3]! >> 4 === (size === 4 ? 2 : 4)
    && knownTable(head.subarray(TABLE, TABLE + TABLE_SIZE)) === size && blank(head.subarray(TABLE + TABLE_SIZE));
  if (!ok) throw new Refused('damaged');
  return { app, head };
}

export type Step = 'erase' | 'app' | 'head' | 'start';
/** Called as each step starts, then as it advances. */
export type Report = (step: Step, done?: number, total?: number) => void;

async function write(board: Board, step: Step, address: number, data: Uint8Array, report: Report) {
  report(step);
  await board.write(address, data, (done, total) => report(step, done, total));
}

/**
 * The oldest chip that the image starts on is in its header (bytes 15-16, major * 100 + minor). The library tells
 * the major revision alone, so only that is compared.
 */
function checkRevision(board: Board, app: Uint8Array) {
  if (board.revision < Math.floor((app[15]! | (app[16]! << 8)) / 100)) throw new Refused('revision');
}

const release = /^v(\d+)\.(\d+)\.(\d+)(?:-beta\.(\d+))?$/;

/** The chosen version is older than the one on the board, or the two cannot be compared. */
export function mayBeOlder(installed: string, chosen: string): boolean {
  const present = installed.slice(installed.indexOf('+') + 1);
  if (present === chosen) return false;
  const [a, b] = [present, chosen].map((name) => release.exec(name)?.slice(1).map((n) => (n === undefined ? Infinity : Number(n))));
  if (!a || !b) return true;
  const at = a.findIndex((n, i) => n !== b[i]);
  return at >= 0 && b[at]! < a[at]!;
}

/** Erases everything, then writes the application and, last, what makes the board start. */
export async function install(board: Board, { app, head }: Required<Version>, report: Report): Promise<void> {
  checkRevision(board, app);
  report('erase');
  await board.eraseAll();
  await write(board, 'app', APP, app, report);
  await write(board, 'head', 0, head, report);
}

/** Writes the application alone; `otadata` is erased only once it is verified, so that it starts. */
export async function update(board: Board, found: Found, { app }: Version, report: Report): Promise<void> {
  if (!found.updatable) throw new Refused('not_updatable');
  checkRevision(board, app);
  await write(board, 'app', APP, app, report);
  report('start');
  await board.write(OTADATA, new Uint8Array(OTADATA_SIZE).fill(0xff));
}
