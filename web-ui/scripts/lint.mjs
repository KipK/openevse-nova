// Source lints run by `npm run check` (design D11, I4, I11; task 4.3).
//  literal-text   a literal user-visible text in a Svelte template (text node, or title / aria-label / placeholder / alt)
//  html-tag       `{@html}` or `innerHTML` anywhere (I11: untrusted strings are rendered as text)
//  storage-api    sessionStorage, IndexedDB, cookies (I4)
//  local-storage  localStorage outside src/lib/prefs.ts, or in it with a key other than nova.lang / nova.theme (I4)
import { readdirSync, readFileSync, statSync } from 'node:fs';
import { join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from 'svelte/compiler';

export const PREFS_PATH = 'src/lib/prefs.ts';
const ALLOWED_KEYS = new Set(['nova.lang', 'nova.theme']);
const TEXT_ATTRIBUTES = new Set(['title', 'aria-label', 'aria-description', 'aria-valuetext', 'aria-placeholder', 'placeholder', 'alt']);
const HAS_LETTER = /\p{L}/u;

const lineOf = (text, offset) => text.slice(0, offset).split('\n').length;

/** Same length, so offsets and line numbers stay valid: comments become spaces. */
function blankComments(text, svelte) {
  const blank = (m) => m.replace(/[^\n]/g, ' ');
  const out = text.replace(/\/\*[\s\S]*?\*\//g, blank).replace(/(^|[^:'"`])\/\/[^\n]*/g, (m, p) => p + blank(m.slice(p.length)));
  return svelte ? out.replace(/<!--[\s\S]*?-->/g, blank) : out;
}

function* walk(node) {
  if (Array.isArray(node)) {
    for (const n of node) yield* walk(n);
  } else if (node && typeof node === 'object') {
    if (typeof node.type === 'string') yield node;
    if (node.type === 'Attribute') return; // its value is checked by name, not as a text node
    for (const [key, v] of Object.entries(node)) if (key !== 'metadata' && v && typeof v === 'object') yield* walk(v);
  }
}

function lintTemplate(path, text, found) {
  const { fragment } = parse(text, { modern: true });
  for (const node of walk(fragment)) {
    if (node.type === 'Text' && HAS_LETTER.test(node.data)) {
      found.push({ rule: 'literal-text', line: lineOf(text, node.start), message: `literal text "${node.data.trim().slice(0, 40)}": use t('key')` });
    } else if (node.type === 'HtmlTag') {
      found.push({ rule: 'html-tag', line: lineOf(text, node.start), message: '{@html} is not allowed (I11)' });
    } else if (node.type === 'Attribute' && TEXT_ATTRIBUTES.has(node.name.toLowerCase())) {
      const values = node.value === true ? [] : [node.value].flat();
      for (const v of values) {
        const literal = v.type === 'Text' ? v.data : v.type === 'ExpressionTag' && v.expression.type === 'Literal' && typeof v.expression.value === 'string' ? v.expression.value : '';
        if (HAS_LETTER.test(literal)) {
          found.push({ rule: 'literal-text', line: lineOf(text, node.start), message: `literal text in ${node.name}="${literal.slice(0, 40)}": use t('key')` });
        }
      }
    }
  }
}

function lintCode(path, text, found) {
  const code = blankComments(text, path.endsWith('.svelte'));
  const report = (rule, re, message, filter = () => true) => {
    for (const m of code.matchAll(re)) if (filter(m)) found.push({ rule, line: lineOf(code, m.index), message });
  };
  report('html-tag', /\b(?:innerHTML|outerHTML|insertAdjacentHTML)\b/g, 'HTML string injection is not allowed (I11)');
  report('storage-api', /\bsessionStorage\b|\bindexedDB\b|\bdocument\s*\.\s*cookie\b|\bcookieStore\b/g, 'sessionStorage, IndexedDB and cookies are not allowed (I4)');
  if (path !== PREFS_PATH) {
    report('local-storage', /\blocalStorage\b/g, `localStorage is only for ${PREFS_PATH}`);
    return;
  }
  const keys = [...ALLOWED_KEYS].map((k) => k.replace('.', '\\.')).join('|');
  const allowedCall = new RegExp(`\\blocalStorage\\b(?!\\s*\\.\\s*(?:getItem|setItem|removeItem)\\s*\\(\\s*(['"])(?:${keys})\\1)`, 'g');
  report('local-storage', allowedCall, 'localStorage in prefs: only getItem, setItem or removeItem with a literal nova.lang or nova.theme key');
}

/** @returns {{rule: string, line: number, message: string}[]} `path` is relative to web-ui/ and decides the kind. */
export function lintSource(path, text) {
  const found = [];
  if (path.endsWith('.svelte')) lintTemplate(path, text, found);
  lintCode(path, text, found);
  return found;
}

function* files(dir) {
  for (const name of readdirSync(dir).sort()) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) yield* files(p);
    else if (/\.(svelte|ts|js|mjs)$/.test(name)) yield p;
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const root = fileURLToPath(new URL('..', import.meta.url));
  let count = 0;
  let n = 0;
  for (const file of files(join(root, 'src'))) {
    const rel = relative(root, file);
    n += 1;
    for (const f of lintSource(rel, readFileSync(file, 'utf8'))) {
      console.error(`${rel}:${f.line}: [${f.rule}] ${f.message}`);
      count += 1;
    }
  }
  if (count) {
    console.error(`lint: ${count} problem(s)`);
    process.exit(1);
  }
  console.log(`lint: ${n} source files clean`);
}
