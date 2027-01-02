import { ESPLoader, Transport } from 'esptool-js';
import type { Connect } from './board';

/** Drops what names one unit: the log is pasted into public issues. */
export const anonymous = (line: string) =>
  /\bMAC\b/i.test(line) ? '' : line.replace(/\b(?:[0-9a-f]{2}:){5}[0-9a-f]{2}\b/gi, 'xx:xx:xx:xx:xx:xx');

export const connect: Connect = async (port, log) => {
  const transport = new Transport(port);
  const close = () => transport.disconnect();
  let pending = '';
  const line = (text: string) => {
    const clean = anonymous(pending + text);
    pending = '';
    if (clean.trim()) log(clean.trim());
  };
  const loader = new ESPLoader({
    transport,
    // No change of speed: when it fails the library falls back on a reset that this board does not have.
    baudrate: 115200,
    terminal: { clean: () => {}, write: (text) => (pending += text), writeLine: line },
  });
  try {
    // The board has no automatic reset: the user puts it in download mode by hand.
    await loader.main('no_reset');
    const size = await loader.detectFlashSize();
    return {
      chip: loader.chip.CHIP_NAME,
      // The classic ESP32 class of the library has it; the base class does not declare it.
      revision: await (loader.chip as unknown as { getChipRevision?(l: ESPLoader): Promise<number> }).getChipRevision?.(loader) ?? 0,
      flashMB: size ? parseInt(size) / (size.endsWith('KB') ? 1024 : 1) : undefined,
      read: (address, length) => loader.readFlash(address, length),
      eraseAll: async () => void (await loader.eraseFlash()),
      write: (address, data, progress) =>
        loader.writeFlash({
          fileArray: [{ address, data }],
          // Nothing of the image is changed: what is written is the published file.
          flashMode: 'keep',
          flashFreq: 'keep',
          flashSize: 'keep',
          eraseAll: false,
          compress: true,
          reportProgress: (_, done, total) => progress?.(done, total),
        }),
      close,
    };
  } catch (error) {
    await close().catch(() => {});
    throw error;
  }
};
