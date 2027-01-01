// `lcd.*` are the words of the charger's two-line screen: plain letters, a few characters, and only for the languages it can show.
// Checks the texts of the languages that are not in the image (src/locales/<code>.json): no unknown key, the placeholders of
// the English text, every plural form, no HTML, a size that fits a place of the charger.
// A missing text is only counted, unless `--complete` is given. Usage: node scripts/locales.mjs [--complete] [code…]
import { existsSync, readFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';

const codes = ['fr', 'es', 'de', 'cs', 'nl', 'it', 'pt', 'zh', 'ja', 'ko'];
const maxBytes = 28_608;
const screenLanguages = ['fr', 'es', 'de', 'cs', 'nl', 'it', 'pt'];
const screenColumns = 16;
// A figure follows these words on the same line.
const screenLimits = { 'lcd.ready': 11, 'lcd.pluggedIn': 11, 'lcd.charging': 9, 'lcd.hot': 11, 'lcd.energy': 7, 'lcd.starts': 10, 'lcd.ends': 10 };
const args = process.argv.slice(2);
const complete = args.includes('--complete');
const asked = args.filter(arg => !arg.startsWith('--'));
const read = code => JSON.parse(readFileSync(new URL(`../src/locales/${code}.json`, import.meta.url), 'utf8'));
const placeholders = text => [...new Set(text.match(/\{\w+\}/g))].sort().join(' ');
const en = read('en');
const plural = /\.(one|other)$/;

/** The keys that a language needs: the English ones, with the plural forms that it uses for whole numbers. */
function keysOf(code) {
  const rules = new Intl.PluralRules(code);
  const forms = new Set(Array.from({ length: 201 }, (_, count) => rules.select(count)));
  return new Set(Object.keys(en).flatMap(key => {
    if (key.startsWith('lcd.') && !screenLanguages.includes(code)) return [];
    if (!plural.test(key)) return [key];
    return key.endsWith('.other') ? [...forms, 'other'].map(form => key.replace(plural, `.${form}`)) : [];
  }));
}

let failed = false;
for (const code of asked.length ? asked : codes) {
  if (!codes.includes(code)) throw new Error(`unknown language ${code}`);
  if (!existsSync(new URL(`../src/locales/${code}.json`, import.meta.url))) {
    console.log(`${code}: no file`);
    failed ||= complete;
    continue;
  }
  const texts = read(code);
  const needed = keysOf(code);
  const problems = [];
  for (const [key, text] of Object.entries(texts)) {
    const english = en[key] ?? en[key.replace(/\.\w+$/, '.other')];
    const columns = screenLimits[key] ?? screenColumns;
    if (!needed.has(key) && !(key in en && plural.test(key))) problems.push(`${key}: unknown key`);
    else if (typeof text !== 'string' || !text.trim()) problems.push(`${key}: empty`);
    else if (placeholders(text) !== placeholders(english)) problems.push(`${key}: placeholders "${placeholders(text)}", expected "${placeholders(english)}"`);
    else if (/<\/?[a-z]/i.test(text)) problems.push(`${key}: HTML`);
    else if (key.startsWith('lcd.') && !/^[ -~]+$/.test(text)) problems.push(`${key}: not plain ASCII`);
    else if (key.startsWith('lcd.') && text.length > columns) problems.push(`${key}: ${text.length} characters, ${columns} at most`);
  }
  const missing = [...needed].filter(key => !(key in texts));
  if (complete) problems.push(...missing.map(key => `${key}: missing`));
  const bytes = gzipSync(JSON.stringify(texts), { level: 9 }).length;
  if (bytes > maxBytes) problems.push(`${bytes} B compressed, ${maxBytes} at most`);
  for (const problem of problems) console.error(`${code}: ${problem}`);
  console.log(`${code}: ${Object.keys(texts).length} texts, ${missing.length} missing, ${bytes} B compressed`);
  failed ||= problems.length > 0;
}
process.exit(failed ? 1 : 0);
