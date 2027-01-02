// The translated guides, docs/<code>/, and help texts, docs/help/<code>/, against the English ones. Plain Node.
//   node guides.mjs                     every translation: the problems, and the files whose English text has changed since
//   node guides.mjs --labels <code> <file>   the names on the page that the English file uses, and their translation
//   node guides.mjs --fix <code> <file>      links written with an English section get the translated one
//   node guides.mjs --done <code> <file>     notes the English text that the file translates, if it has no problem
// <file> is `badges.md` or `help/boost.md`. French has its own texts: only the other languages are compared.
import { createHash } from 'node:crypto';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { anchors } from './help.mjs';

const docs = fileURLToPath(new URL('../../docs', import.meta.url));
const locale = code => JSON.parse(readFileSync(fileURLToPath(new URL(`../src/locales/${code}.json`, import.meta.url)), 'utf8'));
const english = locale('en');
const codes = ['es', 'de', 'cs', 'nl', 'it', 'pt', 'zh', 'ja', 'ko', 'hu'];
const sourcesFile = join(docs, 'translations.json');
const sources = existsSync(sourcesFile) ? JSON.parse(readFileSync(sourcesFile, 'utf8')) : {};

const path = (code, file) => file.startsWith('help/') ? join(docs, 'help', code, file.slice(5)) : join(docs, code, file);
const read = (code, file) => readFileSync(path(code, file), 'utf8');
const list = folder => existsSync(folder) ? readdirSync(folder).filter(name => name.endsWith('.md')).sort() : [];
const files = code => [...list(join(docs, code)), ...list(join(docs, 'help', code)).map(name => `help/${name}`)];
const stamp = file => createHash('sha256').update(read('en', file)).digest('hex').slice(0, 12);

const fences = text => text.match(/^ *```[\s\S]*?^ *```$/gm) ?? [];
const prose = text => text.replace(/^ *```[\s\S]*?^ *```$/gm, '');
const all = (text, pattern) => [...prose(text).matchAll(pattern)].map(match => match[1]);
const links = text => all(text, /\]\(([^()\s]+)\)/g);
const names = text => [...new Set([...all(text, /\*\*([^*\n]+)\*\*/g), ...all(text, /(?<!`)`([^`\n]+)`/g)])];

/** The texts of the page that have this English text, without the final stop or the unit that a guide leaves out. */
function translated(name, texts) {
  // "Remove" alone stands for the buttons "Remove {name}".
  const before = Object.keys(english).filter(key => english[key] === `${name} {name}`).map(key => texts[key]?.replace('{name}', '').trim());
  const keys = Object.keys(english).filter(key => english[key] === name || english[key] === `${name}.`);
  return [...new Set([...before, ...keys.map(key => texts[key])].filter(Boolean).map(text => english[keys[0]] !== `${name}.` ? text : text.replace(/[.。]$/, '')))];
}

/** The target that a link of the English file has in the translation. */
function target(code, file, link) {
  const [page, section] = link.split('#');
  const help = file.startsWith('help/');
  const to = page.replace(/^\.\.\/\.\.\/en\//, `../../${code}/`);
  if (!section) return to;
  const guide = help ? page.replace('../../en/', '') : page || file;
  if (guide.includes('/') || !existsSync(path('en', guide))) return link;
  const at = [...anchors(read('en', guide))].indexOf(section);
  const there = existsSync(path(code, guide)) ? [...anchors(read(code, guide))][at] : undefined;
  return `${to}#${there ?? section}`;
}

function fix(code, file) {
  const known = new Map(links(read('en', file)).map(link => [link, target(code, file, link)]));
  const text = read(code, file).replace(/\]\(([^()\s]+)\)/g, (whole, link) =>
    `](${known.get(link) ?? known.get(link.replace(`../../${code}/`, '../../en/')) ?? link})`);
  writeFileSync(path(code, file), text);
}

const count = (text, pattern) => (prose(text).match(pattern) ?? []).length;
const shapes = { headings: /^#{1,6} /gm, 'table rows': /^\s*\|/gm, 'list items': /^\s*(?:-|\d+\.) /gm, pictures: /!\[|<img/g };

function problems(code, file) {
  const [source, text, texts] = [read('en', file), read(code, file), locale(code)];
  const found = [];
  const levels = of => (prose(of).match(/^#{1,6}(?= )/gm) ?? []).join(' ');
  if (levels(source) !== levels(text)) found.push('the headings are not those of the English file');
  for (const [what, pattern] of Object.entries(shapes)) {
    const [there, here] = [count(source, pattern), count(text, pattern)];
    if (there !== here) found.push(`${here} ${what}, ${there} in English`);
  }
  if (fences(source).join('\n') !== fences(text).join('\n')) found.push('a code block differs');
  const guide = !file.startsWith('help/');
  // The first line of a guide leads to the other language.
  const own = of => links(guide ? of.slice(of.indexOf('\n')) : of);
  const [expected, actual] = [own(source).map(link => target(code, file, link)).sort(), own(text).sort()];
  for (const link of new Set(expected.filter(link => !actual.includes(link)))) found.push(`no link to ${link}`);
  for (const link of new Set(actual.filter(link => !expected.includes(link)))) found.push(`a link to ${link}, which the English file has not`);
  if (!guide && !text.startsWith('# ')) found.push('a help text starts with its title');
  const first = `[English](../en/${file})${file === 'README.md' ? '\n' : ' · ['}`;
  if (guide && !text.startsWith(first)) found.push(`the first line must start with ${first.trim()}`);
  for (const name of names(source)) {
    const wanted = translated(name, texts);
    // In English on the charger: the first setup, the page of the original firmware, the names in Home Assistant. Their guides keep them.
    if (wanted.length && ![...wanted, ...(['installation.md', 'home-assistant.md', 'https-access.md', 'switch-to-nova.md'].includes(file) ? [name] : [])].some(one => text.includes(one.replace(/[.:。：]$/, '')))) found.push(`"${name}" is "${wanted.join('" or "')}" on the page`);
    if (!wanted.length && source.includes('`' + name + '`') && !/[a-z]{3} [a-z]/i.test(name) && !text.includes(name) && !text.includes(name.replace('.', ',')) && !text.replace(/(?<=\d)[.,\s\u00a0\u202f](?=\d{3})/g, '').includes(name.replace(/(?<=\d),(?=\d{3})/g, ''))) found.push(`\`${name}\` is missing`);
  }
  const lines = new Set(prose(source).split('\n').filter(line => (line.replace(/\[[^\]]*\]\([^)]*\)|`[^`]*`/g, '').match(/[a-z]{3,}/gi) ?? []).length > 5));
  // The lists of entities of Home Assistant are in English in every language.
  const entities = line => file === 'home-assistant.md' && line.startsWith('- **');
  for (const line of prose(text).split('\n')) if (lines.has(line) && !entities(line)) found.push(`still in English: ${line.slice(0, 60)}`);
  if (!text.endsWith('\n') || text.includes('\r')) found.push('line ends');
  return found;
}

const [action, code, file] = process.argv.slice(2);
if (action === '--labels') {
  for (const name of names(read('en', file))) {
    const there = translated(name, locale(code));
    if (there.length) console.log(`${name}  =>  ${there.join('  or  ')}`);
  }
} else if (action === '--fix') {
  fix(code, file);
} else {
  const pairs = file ? [[code, file]] : codes.flatMap(one => files(one).map(name => [one, name]));
  let failed = 0;
  let old = 0;
  for (const [one, name] of pairs) {
    const key = `${one}/${name}`;
    if (!existsSync(path('en', name))) { console.error(`${key}: no such English file`); failed += 1; continue; }
    if (action !== '--done' && !file && sources[key] && sources[key] !== stamp(name)) { console.log(`${key}: the English text has changed since`); old += 1; continue; }
    const found = problems(one, name);
    for (const problem of found) console.error(`${key}: ${problem}`);
    failed += found.length;
    if (action === '--done' && !found.length) sources[key] = stamp(name);
  }
  if (action === '--done') writeFileSync(sourcesFile, JSON.stringify(Object.fromEntries(Object.entries(sources).sort()), null, 2) + '\n');
  console.log(`guides: ${pairs.length} translations, ${failed} problem(s), ${old} to bring up to date`);
  if (failed) process.exit(1);
}
