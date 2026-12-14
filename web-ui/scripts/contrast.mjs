// Contrast check over the declared token pairs (design D12, task 4.4).
// Text 4.5:1; large text and graphics 3:1. Both themes. Reads only #rrggbb custom properties.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const MIN = { text: 4.5, large: 3, graphic: 3 };

/** Custom properties of every rule whose selector list matches `test`. */
function block(css, test) {
  const props = {};
  const clean = css.replace(/\/\*[\s\S]*?\*\//g, '');
  for (const m of clean.matchAll(/([^{}]+)\{([^{}]*)\}/g)) {
    const selectors = m[1].split(',').map((s) => s.trim());
    if (!selectors.some(test)) continue;
    for (const d of m[2].matchAll(/(--[\w-]+)\s*:\s*(#[0-9a-fA-F]{6})\s*;/g)) props[d[1]] = d[2];
  }
  return props;
}

export function themes(css) {
  const light = block(css, (s) => s === ':root' || s === ":root[data-theme='light']");
  const dark = { ...light, ...block(css, (s) => s === ":root[data-theme='dark']") };
  return { light, dark };
}

function luminance(hex) {
  const ch = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);
  const [r, g, b] = ch.map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function ratio(a, b) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

/** @returns {string[]} one line per failing or undefined pair */
export function checkContrast(css, pairs) {
  const failures = [];
  for (const [theme, props] of Object.entries(themes(css))) {
    for (const kind of Object.keys(MIN)) {
      for (const [fg, bg] of pairs[kind] ?? []) {
        const a = props[`--${fg}`];
        const b = props[`--${bg}`];
        if (!a || !b) {
          failures.push(`${theme}: --${fg} on --${bg}: token not defined`);
          continue;
        }
        const r = ratio(a, b);
        if (r < MIN[kind]) {
          failures.push(`${theme}: --${fg} (${a}) on --${bg} (${b}) is ${r.toFixed(2)}:1, needs ${MIN[kind]}:1 (${kind})`);
        }
      }
    }
  }
  return failures;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const here = fileURLToPath(new URL('.', import.meta.url));
  const css = readFileSync(`${here}../src/tokens.css`, 'utf8');
  const pairs = JSON.parse(readFileSync(`${here}../src/tokens.pairs.json`, 'utf8'));
  const failures = checkContrast(css, pairs);
  if (failures.length) {
    console.error(`contrast: ${failures.length} failing pair(s)\n${failures.join('\n')}`);
    process.exit(1);
  }
  const n = Object.values(pairs).reduce((s, l) => s + l.length, 0);
  console.log(`contrast: ${n} pairs x 2 themes pass`);
}
