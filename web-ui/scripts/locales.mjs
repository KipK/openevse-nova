// `lcd.*` are the words of the charger's two-line screen: plain letters, a few characters, and only for the languages it can show.
// Checks the texts of the languages that are not in the image (src/locales/<code>.json): no unknown key, the placeholders of
// the English text, every plural form, no HTML, a size that fits a place of the charger.
// An old pack may serve a newer image: an English text that changed under the same key since the highest version tag
// fails, unless `reworded.json` holds the key with the new text (the old translations still fit).
// A missing text is only counted, unless `--complete` is given. Usage: node scripts/locales.mjs [--complete] [code…]
// `--pack <dir> <name>…` checks nothing: it writes the packs of the site (tools/release.sh) in <dir>/<name>/, from the
// files of the repository of the current folder, at the version tag <name>, or at the checked out commit for `main`.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { gzipSync } from 'node:zlib';

const codes = ['fr', 'es', 'de', 'cs', 'nl', 'it', 'pt', 'zh', 'ja', 'ko', 'hu'];
const maxBytes = 28_608;
const screenLanguages = ['fr', 'es', 'de', 'cs', 'nl', 'it', 'pt', 'hu'];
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
const git = (...command) => execFileSync('git', command, { cwd: new URL('..', import.meta.url), encoding: 'utf8' });

/** What a charger stores and serves: without the words of its screen, which are in the image. The same bytes for the same texts: the header of gzip holds no time. */
const packOf = texts => gzipSync(JSON.stringify(Object.fromEntries(Object.entries(texts).filter(([key]) => !key.startsWith('lcd.')))), { level: 9 });

function wholeHistory(...where) {
  if (git(...where, 'rev-parse', '--is-shallow-repository').trim() !== 'false') {
    console.error('locales: shallow checkout, the version tags cannot be read: fetch the whole history (`git fetch --unshallow --tags`)');
    process.exit(1);
  }
}

if (args[0] === '--pack') {
  const [, out, ...names] = args;
  const here = ['-C', process.cwd()];
  wholeHistory(...here);
  for (const name of names) {
    const ref = name === 'main' ? 'HEAD' : `refs/tags/${name}`;
    // A version from before a language has no file of it, and so no pack.
    const files = git(...here, 'ls-tree', '--full-tree', '--name-only', ref, 'web-ui/src/locales/').split('\n');
    for (const code of codes) {
      const file = `web-ui/src/locales/${code}.json`;
      if (!files.includes(file)) continue;
      let texts;
      try {
        texts = JSON.parse(git(...here, 'show', `${ref}:${file}`));
        if (texts?.constructor !== Object) throw new Error('not an object of texts');
      } catch (error) {
        console.error(`locales: ${name}: ${file}: ${error.message}`);
        process.exit(1);
      }
      mkdirSync(`${out}/${name}`, { recursive: true });
      writeFileSync(`${out}/${name}/${code}.json.gz`, packOf(texts));
    }
  }
  process.exit(0);
}

/** The highest version tag (the names of tools/release.sh: a beta is below its version), if there is one. */
function lastVersion() {
  wholeHistory();
  const version = /^v\d+\.\d+\.\d+(-beta\.\d+)?$/;
  const tags = git('-c', 'versionsort.suffix=-beta', 'tag', '--list', '--sort=version:refname', 'v*');
  return tags.split('\n').filter(tag => version.test(tag)).at(-1);
}

/** The keys that a language needs: the English ones, with the plural forms that it uses for whole numbers. */
function keysOf(code) {
  const rules = new Intl.PluralRules(code === 'pt' ? 'pt-PT' : code);
  const forms = new Set(Array.from({ length: 201 }, (_, count) => rules.select(count)));
  return new Set(Object.keys(en).flatMap(key => {
    if (key.startsWith('lcd.') && !screenLanguages.includes(code)) return [];
    if (!plural.test(key)) return [key];
    return key.endsWith('.other') ? [...forms, 'other'].map(form => key.replace(plural, `.${form}`)) : [];
  }));
}

let failed = false;
const version = lastVersion();
if (version) {
  const before = JSON.parse(git('show', `${version}:./src/locales/en.json`));
  const reworded = JSON.parse(readFileSync(new URL('reworded.json', import.meta.url), 'utf8'));
  for (const [key, text] of Object.entries(before)) {
    if (!(key in en) || en[key] === text || reworded[key] === en[key]) continue;
    console.error(`en: ${key}: changed since ${version}. Use a new key, or put the new text in scripts/reworded.json if the translations still fit`);
    failed = true;
  }
}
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
  const bytes = packOf(texts).length;
  if (bytes > maxBytes) problems.push(`${bytes} B compressed, ${maxBytes} at most`);
  for (const problem of problems) console.error(`${code}: ${problem}`);
  console.log(`${code}: ${Object.keys(texts).length} texts, ${missing.length} missing, ${bytes} B compressed`);
  failed ||= problems.length > 0;
}
process.exit(failed ? 1 : 0);
