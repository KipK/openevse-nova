/** What the flashing logic asks of a loader. `esptool.ts` is the real one. */
export interface Board {
  /** "ESP32", "ESP32-S3"... */
  chip: string;
  /** Major revision of the chip: 1 for v1.x, 3 for v3.x. */
  revision: number;
  /** From the ID of the flash chip; undefined when it does not tell. */
  flashMB: number | undefined;
  read(address: number, size: number): Promise<Uint8Array>;
  eraseAll(): Promise<void>;
  /** Erases the sectors it needs, writes, and throws when the flash does not read back the same. */
  write(address: number, data: Uint8Array, progress?: (done: number, total: number) => void): Promise<void>;
  close(): Promise<void>;
}

export type Connect = (port: SerialPort, log: (line: string) => void) => Promise<Board>;
