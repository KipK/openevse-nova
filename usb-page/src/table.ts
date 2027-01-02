/** The partition tables of Nova (the original firmware has the same), read from `partitions/*.csv`. */
import csv4 from '../../partitions/min_spiffs.csv?raw';
import csv16 from '../../partitions/openevse_16mb.csv?raw';

export interface Entry { name: string; type: number; subtype: number; offset: number; size: number; flags: number }

const types: Record<string, number> = { app: 0, data: 1 };
const subtypes: Record<string, number> = { ota: 0, nvs: 2, coredump: 3, spiffs: 0x82, ota_0: 0x10, ota_1: 0x11 };

const fromCsv = (csv: string): Entry[] =>
  csv.split('\n').filter((row) => row.trim() && !row.startsWith('#')).map((row) => {
    const [name, type, subtype, offset, size] = row.split(',').map((field) => field.trim()) as [string, string, string, string, string];
    return { name, type: types[type]!, subtype: subtypes[subtype]!, offset: Number(offset), size: Number(size), flags: 0 };
  });

export const tables = { 4: fromCsv(csv4), 16: fromCsv(csv16) };
export type Size = keyof typeof tables;

/** The binary table as the flash holds it at 0x8000: 32 bytes an entry, up to the first that is not one. */
export function parseTable(bytes: Uint8Array): Entry[] {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const entries: Entry[] = [];
  for (let at = 0; at + 32 <= bytes.length && view.getUint16(at, true) === 0x50aa; at += 32) {
    entries.push({
      type: bytes[at + 2]!,
      subtype: bytes[at + 3]!,
      offset: view.getUint32(at + 4, true),
      size: view.getUint32(at + 8, true),
      name: new TextDecoder().decode(bytes.subarray(at + 12, at + 28)).replace(/\0.*$/, ''),
      flags: view.getUint32(at + 28, true),
    });
  }
  return entries;
}

const key = (entries: Entry[]) => JSON.stringify(entries.map((e) => [e.name, e.type, e.subtype, e.offset, e.size, e.flags]));

/** Which of the two tables of Nova this is, exactly; undefined for any other. */
export const knownTable = (bytes: Uint8Array): Size | undefined => {
  const found = key(parseTable(bytes));
  return ([4, 16] as const).find((size) => key(tables[size]) === found);
};
