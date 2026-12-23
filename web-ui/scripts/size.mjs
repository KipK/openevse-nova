// Early size feedback (not the gate: the gate is the firmware host test, D13). zlib level 9 per file and total.
import { readdirSync, readFileSync } from 'node:fs';
import { gzipSync, constants } from 'node:zlib';
import { fileURLToPath } from 'node:url';

const dir = fileURLToPath(new URL('../../firmware/esp32/ui/', import.meta.url));
const files = readdirSync(dir).sort();
const expected = ['app.js', 'apple-touch-icon.png', 'icon-512.png', 'index.html', 'manifest.webmanifest', 'success.html'];
if (files.join() !== expected.join()) {
  console.error(`size: expected exactly ${expected.join(', ')} in firmware/esp32/ui, found: ${files.join(', ')}`);
  process.exit(1);
}
let total = 0;
const parts = files.map((f) => {
  const raw = readFileSync(dir + f);
  const gz = gzipSync(raw, { level: 9, memLevel: 9, windowBits: 15, strategy: constants.Z_DEFAULT_STRATEGY }).length;
  total += gz;
  return `${f} ${raw.length} B -> ${gz} B`;
});
console.log(`ui size (zlib-9): ${parts.join(', ')}; total ${total} B gzip. Not the gate's figure: the firmware compresses\n` +
  'with zopfli, a few kB smaller, against 110592 B (cargo test -p api --test ui_budget -- --nocapture)');
